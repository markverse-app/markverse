//! Pure-Rust multi-turn companion chat state (`ChatConversation`), visible
//! `@` context attachments, and Markdown proposal extraction for M4.

use super::{
    ChatMessage, ChatRole, ContextBudget, ContextItem, ContextKind, Usage, assemble_context_block,
    inline::strip_accidental_markdown_fence,
    protocol::{apply_mv_patch, encode_numbered_blocks},
    tools::{AgentToolTrace, strip_tool_calls},
};
use std::{collections::HashSet, path::PathBuf};

/// One user-visible `@` context attachment staged for the next chat turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatAttachment {
    pub id: String,
    pub kind: ContextKind,
    pub label: String,
    pub path: Option<PathBuf>,
    pub content: String,
}

impl ChatAttachment {
    pub fn char_count(&self) -> usize {
        self.content.chars().count()
    }
}

/// Interaction mode of the side-drawer AI Companion.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatMode {
    /// Document-editing agent: emits structured `<mv_doc>` edit cards alongside concise notes.
    #[default]
    Edit,
    /// Read-only Q&A, brainstorming, and review without unsolicited full-document rewrites.
    Ask,
}

/// Target editor operation proposed inside a `<mv_doc>` envelope.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DocProposalOp {
    #[default]
    ReplaceDoc,
    ReplaceSelection,
    InsertAtCursor,
    AppendDoc,
}

impl DocProposalOp {
    fn from_attr(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "replace_selection" | "selection" => Self::ReplaceSelection,
            "insert" | "insert_at_cursor" | "cursor" => Self::InsertAtCursor,
            "append" | "append_doc" => Self::AppendDoc,
            _ => Self::ReplaceDoc,
        }
    }
}

/// Structured, ready-to-apply Markdown proposal extracted from `<mv_doc>...</mv_doc>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocProposal {
    pub op: DocProposalOp,
    pub summary: String,
    pub markdown: String,
    pub complete: bool,
}

impl DocProposal {
    pub fn line_count(&self) -> usize {
        if self.markdown.trim().is_empty() {
            0
        } else {
            self.markdown.lines().count()
        }
    }
}

/// Result of splitting an assistant reply into conversational prose and an optional
/// structured document edit proposal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedAssistantReply {
    pub prose_before: String,
    pub proposal: Option<DocProposal>,
    pub prose_after: String,
}

/// Review decision state for a `<mv_doc>` proposal card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalStatus {
    #[default]
    Pending,
    Applied,
    Rejected,
}

/// Which expanded body (if any) is currently shown on a `<mv_doc>` proposal card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProposalViewMode {
    #[default]
    Collapsed,
    Diff,
    Preview,
}

/// One contiguous change group (hunk) in a unified line diff that can be
/// individually accepted or skipped in the Diff Review Drawer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffHunk {
    pub id: usize,
    pub old_start: usize,
    pub old_end: usize,
    pub new_start: usize,
    pub new_end: usize,
    pub added: usize,
    pub removed: usize,
}

/// One row in a unified line diff for a document edit proposal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffRow {
    HunkHeader {
        hunk_id: usize,
        added: usize,
        removed: usize,
    },
    Context {
        old_line: usize,
        new_line: usize,
        text: String,
    },
    Removed {
        hunk_id: usize,
        old_line: usize,
        text: String,
    },
    Added {
        hunk_id: usize,
        new_line: usize,
        text: String,
    },
    Separator(usize),
}

/// Summary and collapsed-context hunks of a unified line diff.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LineDiff {
    pub added: usize,
    pub removed: usize,
    pub hunks: Vec<DiffHunk>,
    pub rows: Vec<DiffRow>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DiffOp {
    Equal(usize, usize),
    Remove(usize),
    Add(usize),
}

fn compute_diff_ops<'a>(old_lines: &[&'a str], new_lines: &[&'a str]) -> Vec<DiffOp> {
    // Fast-path common prefix & suffix trimming so unchanged edges cost O(n).
    let mut prefix = 0usize;
    let min_len = old_lines.len().min(new_lines.len());
    while prefix < min_len && old_lines[prefix] == new_lines[prefix] {
        prefix += 1;
    }
    let mut suffix = 0usize;
    while suffix < (old_lines.len() - prefix).min(new_lines.len() - prefix)
        && old_lines[old_lines.len() - 1 - suffix] == new_lines[new_lines.len() - 1 - suffix]
    {
        suffix += 1;
    }

    let old_mid = &old_lines[prefix..old_lines.len() - suffix];
    let new_mid = &new_lines[prefix..new_lines.len() - suffix];

    let mut ops: Vec<DiffOp> = Vec::with_capacity(old_lines.len() + new_lines.len());
    for i in 0..prefix {
        ops.push(DiffOp::Equal(i, i));
    }

    // Bounded LCS DP on the changed middle region (guard against huge O(N*M) matrices).
    if old_mid.len().saturating_mul(new_mid.len()) <= 160_000 {
        let m = old_mid.len();
        let n = new_mid.len();
        let mut dp = vec![0u32; (m + 1) * (n + 1)];
        let stride = n + 1;
        for i in (0..m).rev() {
            for j in (0..n).rev() {
                dp[i * stride + j] = if old_mid[i] == new_mid[j] {
                    dp[(i + 1) * stride + (j + 1)] + 1
                } else {
                    dp[(i + 1) * stride + j].max(dp[i * stride + (j + 1)])
                };
            }
        }
        let (mut i, mut j) = (0usize, 0usize);
        while i < m && j < n {
            if old_mid[i] == new_mid[j] {
                ops.push(DiffOp::Equal(prefix + i, prefix + j));
                i += 1;
                j += 1;
            } else if dp[(i + 1) * stride + j] >= dp[i * stride + (j + 1)] {
                ops.push(DiffOp::Remove(prefix + i));
                i += 1;
            } else {
                ops.push(DiffOp::Add(prefix + j));
                j += 1;
            }
        }
        while i < m {
            ops.push(DiffOp::Remove(prefix + i));
            i += 1;
        }
        while j < n {
            ops.push(DiffOp::Add(prefix + j));
            j += 1;
        }
    } else {
        for i in 0..old_mid.len() {
            ops.push(DiffOp::Remove(prefix + i));
        }
        for j in 0..new_mid.len() {
            ops.push(DiffOp::Add(prefix + j));
        }
    }

    let old_tail_start = old_lines.len() - suffix;
    let new_tail_start = new_lines.len() - suffix;
    for k in 0..suffix {
        ops.push(DiffOp::Equal(old_tail_start + k, new_tail_start + k));
    }

    ops
}

/// Compute a code-editor-style unified line diff with 2 lines of surrounding context
/// around each change, structured hunks for per-hunk Accept/Skip review, and collapsed
/// separators for long unchanged stretches.
pub fn compute_line_diff(old: &str, new: &str) -> LineDiff {
    let old_lines: Vec<&str> = old.lines().collect();
    let new_lines: Vec<&str> = new.lines().collect();
    let ops = compute_diff_ops(&old_lines, &new_lines);

    let mut added = 0usize;
    let mut removed = 0usize;
    let mut keep = vec![false; ops.len()];
    let mut op_hunk: Vec<Option<usize>> = vec![None; ops.len()];
    let mut hunks: Vec<DiffHunk> = Vec::new();
    const CONTEXT: usize = 2;

    let mut idx = 0usize;
    while idx < ops.len() {
        if matches!(ops[idx], DiffOp::Equal(_, _)) {
            idx += 1;
            continue;
        }
        let hunk_id = hunks.len();
        let mut h_old_start: Option<usize> = None;
        let mut h_old_end = 0usize;
        let mut h_new_start: Option<usize> = None;
        let mut h_new_end = 0usize;
        let mut h_added = 0usize;
        let mut h_removed = 0usize;

        while idx < ops.len() && !matches!(ops[idx], DiffOp::Equal(_, _)) {
            op_hunk[idx] = Some(hunk_id);
            let lo = idx.saturating_sub(CONTEXT);
            let hi = (idx + CONTEXT + 1).min(ops.len());
            for flag in &mut keep[lo..hi] {
                *flag = true;
            }
            match ops[idx] {
                DiffOp::Remove(oi) => {
                    removed += 1;
                    h_removed += 1;
                    h_old_start.get_or_insert(oi);
                    h_old_end = oi + 1;
                }
                DiffOp::Add(ni) => {
                    added += 1;
                    h_added += 1;
                    h_new_start.get_or_insert(ni);
                    h_new_end = ni + 1;
                }
                DiffOp::Equal(_, _) => {}
            }
            idx += 1;
        }

        hunks.push(DiffHunk {
            id: hunk_id,
            old_start: h_old_start.unwrap_or(0),
            old_end: h_old_end,
            new_start: h_new_start.unwrap_or(0),
            new_end: h_new_end,
            added: h_added,
            removed: h_removed,
        });
    }

    let mut rows: Vec<DiffRow> = Vec::new();
    let mut hidden_run = 0usize;
    let mut active_hunk: Option<usize> = None;

    for (idx, op) in ops.iter().enumerate() {
        if !keep[idx] {
            hidden_run += 1;
            active_hunk = None;
            continue;
        }
        if hidden_run > 0 {
            rows.push(DiffRow::Separator(hidden_run));
            hidden_run = 0;
        }
        match *op {
            DiffOp::Equal(oi, ni) => {
                active_hunk = None;
                rows.push(DiffRow::Context {
                    old_line: oi + 1,
                    new_line: ni + 1,
                    text: old_lines[oi].to_owned(),
                });
            }
            DiffOp::Remove(oi) => {
                let hid = op_hunk[idx].unwrap_or(0);
                if active_hunk != Some(hid) {
                    active_hunk = Some(hid);
                    let h = &hunks[hid];
                    rows.push(DiffRow::HunkHeader {
                        hunk_id: hid,
                        added: h.added,
                        removed: h.removed,
                    });
                }
                rows.push(DiffRow::Removed {
                    hunk_id: hid,
                    old_line: oi + 1,
                    text: old_lines[oi].to_owned(),
                });
            }
            DiffOp::Add(ni) => {
                let hid = op_hunk[idx].unwrap_or(0);
                if active_hunk != Some(hid) {
                    active_hunk = Some(hid);
                    let h = &hunks[hid];
                    rows.push(DiffRow::HunkHeader {
                        hunk_id: hid,
                        added: h.added,
                        removed: h.removed,
                    });
                }
                rows.push(DiffRow::Added {
                    hunk_id: hid,
                    new_line: ni + 1,
                    text: new_lines[ni].to_owned(),
                });
            }
        }
    }
    if hidden_run > 0 && !rows.is_empty() {
        rows.push(DiffRow::Separator(hidden_run));
    }

    LineDiff {
        added,
        removed,
        hunks,
        rows,
    }
}

/// Reconstruct the final document by applying only accepted hunks (skipping any hunk ID
/// in `rejected_hunks`), preserving original CRLF/LF line endings and trailing newline.
pub fn apply_selected_hunks(old: &str, new: &str, rejected_hunks: &HashSet<usize>) -> String {
    if rejected_hunks.is_empty() {
        return new.to_owned();
    }
    let old_lines: Vec<&str> = old.lines().collect();
    let new_lines: Vec<&str> = new.lines().collect();
    let ops = compute_diff_ops(&old_lines, &new_lines);

    let mut out_lines: Vec<&str> = Vec::with_capacity(new_lines.len());
    let mut idx = 0usize;
    let mut hunk_id = 0usize;

    while idx < ops.len() {
        match ops[idx] {
            DiffOp::Equal(oi, _) => {
                out_lines.push(old_lines[oi]);
                idx += 1;
            }
            DiffOp::Remove(_) | DiffOp::Add(_) => {
                let rejected = rejected_hunks.contains(&hunk_id);
                while idx < ops.len() && !matches!(ops[idx], DiffOp::Equal(_, _)) {
                    match ops[idx] {
                        DiffOp::Remove(oi) if rejected => out_lines.push(old_lines[oi]),
                        DiffOp::Add(ni) if !rejected => out_lines.push(new_lines[ni]),
                        _ => {}
                    }
                    idx += 1;
                }
                hunk_id += 1;
            }
        }
    }

    let nl = if old.contains("\r\n") { "\r\n" } else { "\n" };
    let mut joined = out_lines.join(nl);
    if (old.ends_with('\n') || new.ends_with('\n')) && !joined.is_empty() {
        joined.push_str(nl);
    }
    joined
}

/// One rendered turn in the companion chat timeline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatTurn {
    pub id: u64,
    pub role: ChatRole,
    pub content: String,
    pub reasoning: String,
    pub show_reasoning: bool,
    pub proposal_view: ProposalViewMode,
    pub base_document: Option<String>,
    pub proposal_status: ProposalStatus,
    pub accepted_hunks: HashSet<usize>,
    pub rejected_hunks: HashSet<usize>,
    pub tool_traces: Vec<AgentToolTrace>,
    pub attachment_labels: Vec<String>,
    pub streaming: bool,
    pub error: Option<String>,
    pub usage: Option<Usage>,
}

const MAX_STORED_TURNS: usize = 64;
const MAX_ATTACHMENTS: usize = 16;

/// Complete state of a workspace-local companion chat conversation.
#[derive(Clone, Debug, Default)]
pub struct ChatConversation {
    next_turn_id: u64,
    pub mode: ChatMode,
    pub turns: Vec<ChatTurn>,
    pub attachments: Vec<ChatAttachment>,
}

impl ChatConversation {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_persisted(next_turn_id: u64, mode: ChatMode, turns: Vec<ChatTurn>) -> Self {
        let max_id = turns.iter().map(|t| t.id).max().unwrap_or(0);
        Self {
            next_turn_id: next_turn_id.max(max_id),
            mode,
            turns,
            attachments: Vec::new(),
        }
    }

    pub fn next_turn_id(&self) -> u64 {
        self.next_turn_id
    }

    pub fn has_turns(&self) -> bool {
        !self.turns.is_empty()
    }

    pub fn user_turn_count(&self) -> usize {
        self.turns
            .iter()
            .filter(|t| t.role == ChatRole::User)
            .count()
    }

    pub fn total_usage(&self) -> Usage {
        let mut total = Usage::default();
        for turn in &self.turns {
            if let Some(u) = turn.usage {
                total.accumulate(u);
            }
        }
        total
    }

    pub fn add_attachment(&mut self, att: ChatAttachment) {
        if let Some(existing) = self.attachments.iter_mut().find(|a| a.id == att.id) {
            *existing = att;
        } else {
            if self.attachments.len() >= MAX_ATTACHMENTS {
                self.attachments.remove(0);
            }
            self.attachments.push(att);
        }
    }

    pub fn remove_attachment(&mut self, id: &str) {
        self.attachments.retain(|a| a.id != id);
    }

    pub fn has_attachment(&self, id: &str) -> bool {
        self.attachments.iter().any(|a| a.id == id)
    }

    pub fn clear(&mut self) {
        self.turns.clear();
        self.attachments.clear();
    }

    /// Push a user turn + placeholder streaming assistant turn, returning `(assistant_turn_id, extra_system, messages)`.
    pub fn begin_turn(&mut self, user_text: String) -> (u64, String, Vec<ChatMessage>) {
        self.begin_turn_with_options(user_text, false, None)
    }

    /// Push a user turn + placeholder streaming assistant turn with optional workspace tools
    /// and local editorial style guide (`.markverse/style.md`).
    pub fn begin_turn_with_options(
        &mut self,
        user_text: String,
        workspace_tools_enabled: bool,
        style_guide: Option<&str>,
    ) -> (u64, String, Vec<ChatMessage>) {
        let labels: Vec<String> = self.attachments.iter().map(|a| a.label.clone()).collect();
        let ctx_items: Vec<ContextItem> = self
            .attachments
            .iter()
            .map(|a| {
                // Annotate attached active document with `<block id="bN">` markers so the
                // agent can emit surgical `<mv_patch>` edits without re-emitting untouched blocks.
                let content =
                    if a.kind == ContextKind::ActiveDocument && !a.content.trim().is_empty() {
                        encode_numbered_blocks(&a.content)
                    } else {
                        a.content.clone()
                    };
                ContextItem {
                    kind: a.kind.clone(),
                    label: a.label.clone(),
                    path: a.path.clone(),
                    content,
                }
            })
            .collect();
        let assembled_ctx = assemble_context_block(&ctx_items, ContextBudget::default());

        let base_document = self
            .attachments
            .iter()
            .find(|a| a.kind == ContextKind::ActiveDocument)
            .map(|a| a.content.clone());

        self.next_turn_id += 1;
        let user_id = self.next_turn_id;
        self.turns.push(ChatTurn {
            id: user_id,
            role: ChatRole::User,
            content: user_text.clone(),
            reasoning: String::new(),
            show_reasoning: false,
            proposal_view: ProposalViewMode::Collapsed,
            base_document: None,
            proposal_status: ProposalStatus::Pending,
            accepted_hunks: HashSet::new(),
            rejected_hunks: HashSet::new(),
            tool_traces: Vec::new(),
            attachment_labels: labels,
            streaming: false,
            error: None,
            usage: None,
        });

        // Build bounded history (up to last 16 completed turns) + latest user message with visible context.
        let mut messages: Vec<ChatMessage> = Vec::new();
        let prior = &self.turns[..self.turns.len().saturating_sub(1)];
        let start = prior.len().saturating_sub(16);
        for turn in &prior[start..] {
            if turn.error.is_some() || turn.content.trim().is_empty() {
                continue;
            }
            messages.push(ChatMessage {
                role: turn.role,
                content: turn.content.clone(),
            });
        }
        let latest_content = if assembled_ctx.is_empty() {
            user_text
        } else {
            format!("{assembled_ctx}\n<user_request>\n{user_text}\n</user_request>")
        };
        messages.push(ChatMessage::user(latest_content));

        self.next_turn_id += 1;
        let assistant_id = self.next_turn_id;
        self.turns.push(ChatTurn {
            id: assistant_id,
            role: ChatRole::Assistant,
            content: String::new(),
            reasoning: String::new(),
            show_reasoning: false,
            proposal_view: ProposalViewMode::Collapsed,
            base_document,
            proposal_status: ProposalStatus::Pending,
            accepted_hunks: HashSet::new(),
            rejected_hunks: HashSet::new(),
            tool_traces: Vec::new(),
            attachment_labels: Vec::new(),
            streaming: true,
            error: None,
            usage: None,
        });
        if self.turns.len() > MAX_STORED_TURNS {
            let excess = self.turns.len() - MAX_STORED_TURNS;
            self.turns.drain(..excess);
        }

        let mut extra_system = super::prompt::COMPANION_AGENT_SYSTEM_PROMPT.to_owned();
        if workspace_tools_enabled {
            extra_system.push_str("\n\n");
            extra_system.push_str(super::prompt::COMPANION_WORKSPACE_TOOLS_PROMPT);
        }
        if let Some(guide) = style_guide.map(str::trim).filter(|s| !s.is_empty()) {
            extra_system.push_str("\n\n<editorial_style_guide>\n");
            extra_system.push_str(guide);
            extra_system.push_str("\n</editorial_style_guide>");
        }

        (assistant_id, extra_system, messages)
    }

    pub fn push_tool_trace(&mut self, turn_id: u64, trace: AgentToolTrace) {
        if let Some(turn) = self.turns.iter_mut().find(|t| t.id == turn_id) {
            turn.tool_traces.push(trace);
        }
    }

    pub fn reset_turn_content(&mut self, turn_id: u64) {
        if let Some(turn) = self.turns.iter_mut().find(|t| t.id == turn_id) {
            turn.content.clear();
        }
    }

    pub fn mark_proposal_hunk_accepted(&mut self, turn_id: u64, hunk_id: usize) {
        if let Some(turn) = self.turns.iter_mut().find(|t| t.id == turn_id) {
            turn.rejected_hunks.remove(&hunk_id);
            turn.accepted_hunks.insert(hunk_id);
        }
    }

    pub fn unmark_proposal_hunk_accepted(&mut self, turn_id: u64, hunk_id: usize) {
        if let Some(turn) = self.turns.iter_mut().find(|t| t.id == turn_id) {
            turn.accepted_hunks.remove(&hunk_id);
            if turn.proposal_status == ProposalStatus::Applied {
                turn.proposal_status = ProposalStatus::Pending;
            }
        }
    }

    pub fn mark_all_remaining_hunks_accepted(&mut self, turn_id: u64, total_hunks: usize) {
        if let Some(turn) = self.turns.iter_mut().find(|t| t.id == turn_id) {
            for id in 0..total_hunks {
                if !turn.rejected_hunks.contains(&id) {
                    turn.accepted_hunks.insert(id);
                }
            }
            turn.proposal_status = ProposalStatus::Applied;
        }
    }

    pub fn reset_proposal_hunk_decisions(&mut self, turn_id: u64, status: ProposalStatus) {
        if let Some(turn) = self.turns.iter_mut().find(|t| t.id == turn_id) {
            turn.accepted_hunks.clear();
            turn.proposal_status = status;
        }
    }

    pub fn toggle_proposal_hunk(&mut self, turn_id: u64, hunk_id: usize) {
        if let Some(turn) = self.turns.iter_mut().find(|t| t.id == turn_id)
            && !turn.accepted_hunks.contains(&hunk_id)
            && !turn.rejected_hunks.remove(&hunk_id)
        {
            turn.rejected_hunks.insert(hunk_id);
        }
    }

    pub fn push_delta(&mut self, turn_id: u64, delta: &str, reasoning: bool) {
        if let Some(turn) = self.turns.iter_mut().find(|t| t.id == turn_id) {
            if reasoning {
                turn.reasoning.push_str(delta);
            } else {
                turn.content.push_str(delta);
            }
        }
    }

    pub fn finish_turn(&mut self, turn_id: u64, error: Option<String>) {
        if let Some(turn) = self.turns.iter_mut().find(|t| t.id == turn_id) {
            turn.streaming = false;
            if let Some(err) = error {
                let has_partial = !turn.content.trim().is_empty();
                if has_partial {
                    // If the stream dropped mid-<mv_doc>, auto-close the envelope so
                    // already-received Markdown remains a clean, insertable draft card.
                    if turn.content.contains("<mv_doc") && !turn.content.contains("</mv_doc>") {
                        turn.content.push_str("\n</mv_doc>");
                    }
                    turn.error = Some(format!("{err}（已保留中断前生成的内容）"));
                } else {
                    turn.error = Some(err);
                }
            } else if turn.content.trim().is_empty() && turn.reasoning.trim().is_empty() {
                turn.error = Some("模型未返回有效回复，请重试".into());
            }
        }
    }

    pub fn record_turn_usage(&mut self, turn_id: u64, usage: Usage) {
        if usage.is_empty() {
            return;
        }
        if let Some(turn) = self.turns.iter_mut().find(|t| t.id == turn_id) {
            turn.usage = Some(usage);
        }
    }

    pub fn toggle_reasoning(&mut self, turn_id: u64) {
        if let Some(turn) = self.turns.iter_mut().find(|t| t.id == turn_id) {
            turn.show_reasoning = !turn.show_reasoning;
        }
    }

    pub fn toggle_proposal_view(&mut self, turn_id: u64, target: ProposalViewMode) {
        if let Some(turn) = self.turns.iter_mut().find(|t| t.id == turn_id) {
            turn.proposal_view = if turn.proposal_view == target {
                ProposalViewMode::Collapsed
            } else {
                target
            };
        }
    }

    pub fn set_proposal_status(&mut self, turn_id: u64, status: ProposalStatus) {
        if let Some(turn) = self.turns.iter_mut().find(|t| t.id == turn_id) {
            turn.proposal_status = status;
        }
    }

    pub fn set_mode(&mut self, mode: ChatMode) {
        self.mode = mode;
    }
}

/// Remove any inline `<think>...</think>`, `<thinking>...</thinking>`,
/// `<thought>...</thought>`, or `<reasoning>...</reasoning>` blocks
/// (case-insensitive, including unclosed trailing blocks during streaming).
pub fn strip_think_blocks(raw: &str) -> String {
    let mut out = raw.to_owned();
    for (open, close) in [
        ("<think>", "</think>"),
        ("<thinking>", "</thinking>"),
        ("<thought>", "</thought>"),
        ("<reasoning>", "</reasoning>"),
    ] {
        loop {
            let lower = out.to_ascii_lowercase();
            let Some(start) = lower.find(open) else {
                break;
            };
            let after_open = start + open.len();
            if let Some(rel_end) = lower[after_open..].find(close) {
                let end = after_open + rel_end + close.len();
                out.replace_range(start..end, "");
            } else {
                out.truncate(start);
                break;
            }
        }
    }
    // Also hide a partial streaming opening think tag at the very start/tail (e.g. `<thin`).
    let trimmed_end = out.trim_end();
    if let Some(lt) = trimmed_end.rfind('<') {
        let tail = &trimmed_end[lt..];
        if !tail.contains('>') {
            let tail_lower = tail.to_ascii_lowercase();
            if ["<think>", "<thinking>", "<thought>", "<reasoning>"]
                .iter()
                .any(|tag| tag.starts_with(&tail_lower))
            {
                out.truncate(lt);
            }
        }
    }
    out
}

/// Strip trailing conversational commentary sections (`改动说明`, `修改说明`, `待你确认`,
/// `Change Notes`, etc.) when falling back to a plain assistant reply that did not use
/// `<mv_doc>`. Never strips content inside fenced code blocks.
fn strip_chat_commentary_sections(raw: &str) -> String {
    let lines: Vec<&str> = raw.lines().collect();
    let mut in_fence = false;
    let mut cut_at: Option<usize> = None;

    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        let clean = trimmed
            .trim_start_matches('#')
            .trim()
            .trim_matches('*')
            .trim_matches('_')
            .trim();
        let is_meta_heading = [
            "改动说明",
            "修改说明",
            "变更说明",
            "优化说明",
            "待你确认",
            "待确认",
            "需要你确认",
            "建议与说明",
            "补充说明",
            "注意事项",
            "Change Notes",
            "Changes Made",
            "Summary of Changes",
            "Optional Follow-up",
            "Follow-up Questions",
            "Questions for You",
            "To Confirm",
        ]
        .iter()
        .any(|marker| {
            let clean_lower = clean.to_lowercase();
            let marker_lower = marker.to_lowercase();
            clean_lower == marker_lower
                || clean_lower.starts_with(&format!("{marker_lower}："))
                || clean_lower.starts_with(&format!("{marker_lower}:"))
        });

        if is_meta_heading && idx > 0 {
            // Also trim a preceding horizontal rule (`---`) if present.
            let mut cut = idx;
            while cut > 0 && lines[cut - 1].trim().is_empty() {
                cut -= 1;
            }
            if cut > 0
                && matches!(
                    lines[cut - 1].trim(),
                    "---" | "***" | "___" | "———" | "----"
                )
            {
                cut -= 1;
            }
            cut_at = Some(cut);
            break;
        }
    }

    match cut_at {
        Some(idx) if idx > 0 => lines[..idx].join("\n").trim().to_owned(),
        _ => raw.trim().to_owned(),
    }
}

fn parse_xml_attr(tag_header: &str, name: &str) -> Option<String> {
    let needle = format!("{name}=");
    let lower = tag_header.to_ascii_lowercase();
    let pos = lower.find(&needle)?;
    let rest = tag_header[pos + needle.len()..].trim_start();
    let quote = rest.chars().next()?;
    if quote == '"' || quote == '\'' {
        let inner = &rest[quote.len_utf8()..];
        let end = inner.find(quote)?;
        Some(inner[..end].trim().to_owned())
    } else {
        let end = rest
            .find(|c: char| c.is_whitespace() || c == '>')
            .unwrap_or(rest.len());
        Some(rest[..end].trim().to_owned())
    }
}

fn unwrap_fence_around_mv_doc(raw: &str) -> String {
    // Handle models that accidentally wrap `<mv_doc>` or `<mv_patch>` inside a ``` fence.
    let mut out = String::with_capacity(raw.len());
    let lines: Vec<&str> = raw.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let trimmed = lines[i].trim();
        if (trimmed.starts_with("```") || trimmed.starts_with("~~~")) && i + 1 < lines.len() && {
            let next = lines[i + 1].trim_start().to_ascii_lowercase();
            next.starts_with("<mv_doc") || next.starts_with("<mv_patch")
        } {
            i += 1;
            continue;
        }
        if (trimmed == "```" || trimmed == "~~~") && i > 0 && {
            let prev = lines[i - 1].trim_end().to_ascii_lowercase();
            prev.ends_with("</mv_doc>") || prev.ends_with("</mv_patch>")
        } {
            i += 1;
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(lines[i]);
        i += 1;
    }
    out
}

/// Split an assistant reply into conversational prose and an optional structured
/// `<mv_doc>` or `<mv_patch>` document edit proposal.
pub fn parse_assistant_reply(reply: &str, streaming: bool) -> ParsedAssistantReply {
    parse_assistant_reply_with_base(reply, None, streaming)
}

/// Like [`parse_assistant_reply`], additionally resolving surgical `<mv_patch>` block
/// edits directly against `base_doc` so untouched blocks stay 100% byte-identical.
pub fn parse_assistant_reply_with_base(
    reply: &str,
    base_doc: Option<&str>,
    streaming: bool,
) -> ParsedAssistantReply {
    let cleaned = unwrap_fence_around_mv_doc(&strip_tool_calls(&strip_think_blocks(reply)));
    let lower = cleaned.to_ascii_lowercase();

    // Prefer surgical `<mv_patch>` when present and `base_doc` is available.
    if let Some(patch_start) = lower.find("<mv_patch") {
        let prose_before = cleaned[..patch_start].trim().to_owned();
        let after_open = &cleaned[patch_start..];
        let Some(gt_rel) = after_open.find('>') else {
            return ParsedAssistantReply {
                prose_before,
                proposal: Some(DocProposal {
                    op: DocProposalOp::ReplaceDoc,
                    summary: String::new(),
                    markdown: String::new(),
                    complete: false,
                }),
                prose_after: String::new(),
            };
        };
        let tag_header = &after_open[..=gt_rel];
        let summary = parse_xml_attr(tag_header, "summary").unwrap_or_default();
        let body_start = patch_start + gt_rel + 1;
        let rest = &cleaned[body_start..];
        let rest_lower = rest.to_ascii_lowercase();
        let (patch_body, prose_after, complete) =
            if let Some(close_rel) = rest_lower.find("</mv_patch>") {
                (
                    &rest[..close_rel],
                    rest[close_rel + "</mv_patch>".len()..].trim().to_owned(),
                    true,
                )
            } else {
                (rest, String::new(), !streaming)
            };

        let resolved_md = if let Some(base) = base_doc {
            apply_mv_patch(base, patch_body).unwrap_or_else(|| {
                if complete {
                    base.to_owned()
                } else {
                    String::new()
                }
            })
        } else {
            super::protocol::streaming_preview_text(patch_body)
        };

        return ParsedAssistantReply {
            prose_before,
            proposal: Some(DocProposal {
                op: DocProposalOp::ReplaceDoc,
                summary,
                markdown: resolved_md,
                complete,
            }),
            prose_after,
        };
    }

    let Some(open_start) = lower.find("<mv_doc") else {
        return ParsedAssistantReply {
            prose_before: cleaned.trim().to_owned(),
            proposal: None,
            prose_after: String::new(),
        };
    };

    let prose_before = cleaned[..open_start].trim().to_owned();
    let after_open = &cleaned[open_start..];
    let Some(gt_rel) = after_open.find('>') else {
        // Still streaming the opening `<mv_doc ...` tag attributes.
        return ParsedAssistantReply {
            prose_before,
            proposal: Some(DocProposal {
                op: DocProposalOp::ReplaceDoc,
                summary: String::new(),
                markdown: String::new(),
                complete: false,
            }),
            prose_after: String::new(),
        };
    };

    let tag_header = &after_open[..=gt_rel];
    let op = parse_xml_attr(tag_header, "op")
        .map(|s| DocProposalOp::from_attr(&s))
        .unwrap_or_default();
    let summary = parse_xml_attr(tag_header, "summary").unwrap_or_default();

    let body_start = open_start + gt_rel + 1;
    let rest = &cleaned[body_start..];
    let rest_lower = rest.to_ascii_lowercase();

    let (raw_md, prose_after, complete) = if let Some(close_rel) = rest_lower.find("</mv_doc>") {
        let md_part = &rest[..close_rel];
        let after_close = &rest[close_rel + "</mv_doc>".len()..];
        (md_part, after_close.trim().to_owned(), true)
    } else {
        (rest, String::new(), !streaming)
    };

    let no_leaked = super::prompt::strip_leaked_protocol_tags(raw_md);
    let unescaped = super::protocol::unescape_llm_xml_entities(&no_leaked, base_doc);
    let unfenced = strip_accidental_markdown_fence(&unescaped).trim();
    let markdown = if complete {
        strip_chat_commentary_sections(unfenced)
    } else {
        unfenced.to_owned()
    };
    ParsedAssistantReply {
        prose_before,
        proposal: Some(DocProposal {
            op,
            summary,
            markdown,
            complete,
        }),
        prose_after,
    }
}

/// Extract clean Markdown from an assistant reply suitable for direct document insertion.
/// Prefers the structured `<mv_doc>` payload when present; otherwise strips `<think>` blocks,
/// accidental outer fences, and trailing commentary sections (`改动说明`, `待你确认`, etc.).
pub fn extract_insertable_markdown(reply: &str) -> String {
    let parsed = parse_assistant_reply(reply, false);
    if let Some(proposal) = parsed.proposal {
        return proposal.markdown;
    }
    let cleaned = super::prompt::strip_leaked_protocol_tags(&strip_think_blocks(reply));
    let unfenced = strip_accidental_markdown_fence(&cleaned);
    strip_chat_commentary_sections(unfenced)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversation_deduplicates_attachments_and_assembles_history() {
        let mut conv = ChatConversation::new();
        conv.add_attachment(ChatAttachment {
            id: "doc:a".into(),
            kind: ContextKind::File,
            label: "需求.md".into(),
            path: Some(PathBuf::from("需求.md")),
            content: "# 需求\n初版".into(),
        });
        conv.add_attachment(ChatAttachment {
            id: "doc:a".into(),
            kind: ContextKind::File,
            label: "需求.md".into(),
            path: Some(PathBuf::from("需求.md")),
            content: "# 需求\n修订版".into(),
        });
        assert_eq!(conv.attachments.len(), 1);
        assert!(conv.attachments[0].content.contains("修订版"));

        let (aid, _sys, msgs) = conv.begin_turn("帮我总结重点".into());
        assert_eq!(msgs.len(), 1);
        assert!(msgs[0].content.contains("修订版"));
        assert!(msgs[0].content.contains("帮我总结重点"));

        conv.push_delta(aid, "核心重点如下：", false);
        conv.push_delta(aid, "\n- 支持多文件上下文", false);
        conv.finish_turn(aid, None);
        assert_eq!(conv.turns.len(), 2);
        assert!(!conv.turns[1].streaming);
        assert_eq!(
            extract_insertable_markdown("```markdown\n- 要点\n```"),
            "- 要点"
        );
    }

    #[test]
    fn parses_mv_doc_proposal_and_isolates_commentary() {
        let reply = "<think>内部思考</think>\n\
            <mv_doc op=\"replace_doc\" summary=\"整理服务器配置与代码高亮\">\n\
            ## MySQL\n\n```yaml\nhost: 127.0.0.1\n```\n\
            </mv_doc>\n\n\
            ### 改动说明\n- 补充 yaml 语法标记\n\n### 待你确认\n1. 是否需要脱敏？";
        let parsed = parse_assistant_reply(reply, false);
        assert!(parsed.prose_before.is_empty());
        let prop = parsed.proposal.expect("should extract mv_doc proposal");
        assert_eq!(prop.op, DocProposalOp::ReplaceDoc);
        assert_eq!(prop.summary, "整理服务器配置与代码高亮");
        assert!(prop.complete);
        assert_eq!(prop.markdown, "## MySQL\n\n```yaml\nhost: 127.0.0.1\n```");
        assert!(parsed.prose_after.contains("改动说明"));
        assert!(parsed.prose_after.contains("待你确认"));
        // Insertable markdown must NEVER include thinking or commentary!
        assert_eq!(
            extract_insertable_markdown(reply),
            "## MySQL\n\n```yaml\nhost: 127.0.0.1\n```"
        );
    }

    #[test]
    fn fallback_strips_think_and_trailing_commentary_sections() {
        let reply = "<think>先分析一下</think>\n## Redis\n\n```yaml\nport: 6379\n```\n\n---\n\n## 改动说明\n- 修正错别字\n\n## 待你确认\n1. 端口对吗？";
        assert_eq!(
            extract_insertable_markdown(reply),
            "## Redis\n\n```yaml\nport: 6379\n```"
        );
    }

    #[test]
    fn strips_leaked_commentary_even_inside_mv_doc_envelope() {
        let reply = "<mv_doc op=\"replace_doc\" summary=\"整理格式\">\n\
            ## MySQL\n\n```yaml\nport: 3306\n```\n\n---\n\n### 改动说明\n- 补齐语法标记\n\
            </mv_doc>";
        let parsed = parse_assistant_reply(reply, false);
        let prop = parsed.proposal.expect("proposal present");
        assert_eq!(prop.markdown, "## MySQL\n\n```yaml\nport: 3306\n```");
    }

    #[test]
    fn computes_unified_line_diff_with_collapsed_context() {
        let old = "a\nb\nc\nd\ne\nf\nold line\ng\nh\ni\nj\nk";
        let new = "a\nb\nc\nd\ne\nf\nnew line 1\nnew line 2\ng\nh\ni\nj\nk";
        let diff = compute_line_diff(old, new);
        assert_eq!(diff.removed, 1);
        assert_eq!(diff.added, 2);
        assert!(matches!(diff.rows.first(), Some(DiffRow::Separator(4))));
        assert!(matches!(diff.rows.last(), Some(DiffRow::Separator(3))));
        assert!(diff.rows.iter().any(
            |r| matches!(r, DiffRow::Removed { old_line: 7, text, .. } if text == "old line")
        ));
        assert!(diff.rows.iter().any(
            |r| matches!(r, DiffRow::Added { new_line: 7, text, .. } if text == "new line 1")
        ));
        assert_eq!(diff.hunks.len(), 1);
    }

    #[test]
    fn apply_selected_hunks_keeps_accepted_and_skips_rejected() {
        let old = "line1\noldA\nline3\nline4\noldB\nline6\n";
        let new = "line1\nnewA\nline3\nline4\nnewB\nline6\n";
        let diff = compute_line_diff(old, new);
        assert_eq!(diff.hunks.len(), 2);

        let mut rejected = HashSet::new();
        rejected.insert(0);
        let partial = apply_selected_hunks(old, new, &rejected);
        assert_eq!(partial, "line1\noldA\nline3\nline4\nnewB\nline6\n");
    }

    #[test]
    fn parse_assistant_reply_resolves_mv_patch_against_base_doc() {
        let base = "# Doc\n\nKeep me untouched.\n\nOld ending.\n";
        let reply = "<mv_patch summary=\"Polish ending\">\n\
            <replace blocks=\"b2\">Crisp ending.</replace>\n\
            </mv_patch>\n\n- Tightened the final sentence.";
        let parsed = parse_assistant_reply_with_base(reply, Some(base), false);
        let prop = parsed.proposal.expect("mv_patch proposal");
        assert_eq!(prop.summary, "Polish ending");
        assert_eq!(
            prop.markdown,
            "# Doc\n\nKeep me untouched.\n\nCrisp ending.\n"
        );
        assert!(parsed.prose_after.contains("Tightened the final sentence"));
    }
}
