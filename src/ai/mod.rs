//! MarkVerse pure-Rust multi-provider AI streaming engine.
//!
//! - Strategy [`AiProvider`] adapters for OpenAI-compatible (OpenAI, DeepSeek,
//!   Qwen, Kimi, OpenRouter, Ollama, Custom), Anthropic Claude, and Google Gemini.
//! - Cooperative cancellation via [`AbortHandle`].
//! - Per-provider API key resolution through [`crate::secrets::SecretStore`]
//!   (never stored in plain `appearance.conf`).
//! - Bounded, transparent context assembly in [`context`].

pub mod chat;
pub mod cli_provider;
pub mod context;
pub mod history;
pub mod inline;
pub mod prompt;
pub mod protocol;
pub mod provider;
pub mod registry;
pub mod sse;
pub mod tools;

pub use chat::{
    ChatAttachment, ChatConversation, ChatMode, ChatTurn, DiffHunk, DiffRow, DocProposal,
    DocProposalOp, LineDiff, ParsedAssistantReply, ProposalStatus, ProposalViewMode,
    apply_selected_hunks, compute_line_diff, extract_insertable_markdown, parse_assistant_reply,
    parse_assistant_reply_with_base, strip_think_blocks,
};
pub use cli_provider::{CliAiProvider, LocalCliKind, detect_cli_binary, is_cli_default_model};
pub use context::{ContextBudget, ContextItem, ContextKind, assemble_context_block};
pub use history::{
    ChatHistoryStore, ChatSessionMeta, HISTORY_SCHEMA, HistoryIndex, MAX_HISTORY_SESSIONS,
    PersistedChatSession, PersistedChatTurn, auto_title_from_prompt, generate_session_id,
    history_dir, normalize_doc_key, normalize_session_title, redact_secrets_for_storage,
};
pub use inline::{
    DiffSegment, GhostInkSession, InlineAiAction, InlineAiPhase, InlineAiSession,
    compute_inline_diff,
};
pub use prompt::{
    CORE_EDITORIAL_CONSTITUTION, DocumentMeta, GHOST_CONTINUE_TEMPERATURE_CAP, TargetKind,
};
pub use protocol::{BlockSpec, DefaultTarget, EditOp, ParsedEditPlan};
pub use provider::{AiProvider, HttpAiProvider};
pub use registry::{AI_PRESETS, AiProtocol, AiProviderPreset, ai_preset};
pub use tools::{
    AgentToolTrace, MAX_AGENT_TOOL_ROUNDS, OpenTabDoc, STYLE_GUIDE_REL_PATH, ToolCall, ToolContext,
    ToolExecution, execute_tool_call, execute_tool_call_in_context, load_workspace_style_guide,
    parse_tool_calls, strip_tool_calls,
};

use crate::{
    preferences::{AiChannelConfig, AiPreferences},
    secrets::{SecretStore, ai_api_key_secret_name},
};
use std::{
    fmt,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// Default calm editorial system prompt when the user leaves custom guidance blank.
pub const DEFAULT_EDITORIAL_SYSTEM_PROMPT: &str = prompt::CORE_EDITORIAL_CONSTITUTION;

/// Cooperative cancellation handle shared between the UI thread and a streaming AI worker.
#[derive(Clone, Debug, Default)]
pub struct AbortHandle {
    cancelled: Arc<AtomicBool>,
}

impl AbortHandle {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn abort(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    pub fn is_aborted(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

/// Structured AI engine errors with user-facing diagnostics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AiError {
    Disabled,
    Config(String),
    Network(String),
    Api(String),
    Protocol(String),
    Cancelled,
}

impl fmt::Display for AiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Disabled => write!(f, "AI 助手当前处于关闭状态"),
            Self::Config(msg) | Self::Network(msg) | Self::Api(msg) | Self::Protocol(msg) => {
                write!(f, "{msg}")
            }
            Self::Cancelled => write!(f, "已取消 AI 生成"),
        }
    }
}

impl std::error::Error for AiError {}

/// Role of a single turn in a conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatRole {
    System,
    User,
    Assistant,
}

/// One message in a [`ChatRequest`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatMessage {
    pub role: ChatRole,
    pub content: String,
}

impl ChatMessage {
    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::User,
            content: content.into(),
        }
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::Assistant,
            content: content.into(),
        }
    }
}

/// Token usage reported by the provider at the end of a stream.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// Prompt/input tokens served from provider prompt cache (`cached_tokens`,
    /// `prompt_cache_hit_tokens`, `cache_read_input_tokens`, `cachedContentTokenCount`).
    pub cached_input_tokens: u64,
    /// Input tokens written into provider prompt cache (`cache_creation_input_tokens`).
    pub cache_creation_input_tokens: u64,
    /// Output tokens spent on chain-of-thought reasoning (`reasoning_tokens`, `thoughtsTokenCount`).
    pub reasoning_tokens: u64,
}

impl Usage {
    pub fn is_empty(&self) -> bool {
        self.input_tokens == 0
            && self.output_tokens == 0
            && self.cached_input_tokens == 0
            && self.cache_creation_input_tokens == 0
            && self.reasoning_tokens == 0
    }

    /// Prompt cache hit ratio in `[0.0, 1.0]`, when input and cached counts are present.
    pub fn cache_hit_ratio(&self) -> Option<f64> {
        if self.input_tokens == 0 || self.cached_input_tokens == 0 {
            return None;
        }
        Some((self.cached_input_tokens.min(self.input_tokens) as f64) / (self.input_tokens as f64))
    }

    /// Accumulate token usage across multiple agent/tool rounds within one turn.
    pub fn accumulate(&mut self, other: Self) {
        self.input_tokens = self.input_tokens.saturating_add(other.input_tokens);
        self.output_tokens = self.output_tokens.saturating_add(other.output_tokens);
        self.cached_input_tokens = self
            .cached_input_tokens
            .saturating_add(other.cached_input_tokens);
        self.cache_creation_input_tokens = self
            .cache_creation_input_tokens
            .saturating_add(other.cache_creation_input_tokens);
        self.reasoning_tokens = self.reasoning_tokens.saturating_add(other.reasoning_tokens);
    }
}

/// Incremental event emitted while streaming an AI completion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StreamEvent {
    Delta(String),
    ReasoningDelta(String),
    Done(Usage),
}

/// Complete parameters for one streaming AI request.
#[derive(Clone, Debug)]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<ChatMessage>,
    pub system_prompt: Option<String>,
    pub temperature: Option<f32>,
    pub max_tokens: Option<u32>,
}

/// Outcome of a live provider connectivity probe (`测试连接`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProbeResult {
    pub latency_ms: u64,
    pub model: String,
    pub reply_preview: String,
}

/// High-level coordinator resolving preferences + OS Keyring secrets into a ready [`AiProvider`].
pub struct AiManager {
    prefs: AiPreferences,
    secrets: Arc<dyn SecretStore>,
}

impl AiManager {
    pub fn new(prefs: AiPreferences, secrets: Arc<dyn SecretStore>) -> Self {
        Self { prefs, secrets }
    }

    pub fn effective_base_url(&self) -> String {
        self.prefs
            .resolved_primary()
            .map(|(ch, _)| ch.effective_base_url().to_owned())
            .unwrap_or_default()
    }

    pub fn effective_model(&self, fast: bool) -> String {
        self.prefs
            .effective_target(fast)
            .map(|(_, m)| m)
            .unwrap_or_default()
    }

    pub fn effective_system_prompt(&self, extra_instruction: Option<&str>) -> String {
        let mut parts = vec![DEFAULT_EDITORIAL_SYSTEM_PROMPT.to_owned()];
        let custom = self.prefs.system_prompt.trim();
        if !custom.is_empty() {
            parts.push(format!(
                "<user_custom_instructions>\n\
                 The user configured the following personal writing & style instructions in Settings. \
                 Prioritize their voice, tone, domain conventions, and terminology rules while still \
                 obeying the output protocol tags and Markdown safety invariants:\n\
                 {custom}\n\
                 </user_custom_instructions>"
            ));
        }
        if let Some(extra) = extra_instruction.map(str::trim).filter(|s| !s.is_empty()) {
            parts.push(extra.to_owned());
        }
        parts.join("\n\n")
    }

    pub fn temperature(&self) -> f32 {
        (f32::from(self.prefs.temperature_x100.min(200))) / 100.0
    }

    pub fn build_provider_for_channel(
        &self,
        ch: &AiChannelConfig,
    ) -> Result<Box<dyn AiProvider>, AiError> {
        if !self.prefs.enabled {
            return Err(AiError::Disabled);
        }
        if ch.is_local_cli() {
            let kind = LocalCliKind::from_preset(ch.preset).unwrap_or(LocalCliKind::Claude);
            return Ok(Box::new(CliAiProvider {
                kind,
                command: ch.base_url.clone(),
            }));
        }
        let key_name = ai_api_key_secret_name(&ch.id);
        let api_key = self.secrets.get(&key_name).map_err(AiError::Config)?;
        Ok(Box::new(HttpAiProvider {
            protocol: ch.protocol,
            base_url: ch.effective_base_url().to_owned(),
            api_key,
            requires_api_key: ch.requires_api_key(),
        }))
    }

    pub fn build_provider(&self) -> Result<Box<dyn AiProvider>, AiError> {
        let (ch, _) = self.prefs.resolved_primary().ok_or_else(|| {
            AiError::Config("请先在「设置 → AI 助手」中配置至少一个 AI 渠道".into())
        })?;
        self.build_provider_for_channel(ch)
    }

    /// Stream a chat request using the configured channel, model, and temperature
    /// (optionally capped by `temperature_cap` for deterministic tasks like fixing/translating).
    #[allow(clippy::too_many_arguments)]
    pub fn stream(
        &self,
        messages: Vec<ChatMessage>,
        extra_system: Option<&str>,
        fast_model: bool,
        max_tokens: Option<u32>,
        temperature_cap: Option<f32>,
        abort: &AbortHandle,
        on_event: &mut dyn FnMut(StreamEvent),
    ) -> Result<Usage, AiError> {
        if !self.prefs.enabled {
            return Err(AiError::Disabled);
        }
        let (channel, model) = self.prefs.effective_target(fast_model).ok_or_else(|| {
            AiError::Config("请先在「设置 → AI 助手」中启用并配置 AI 渠道".into())
        })?;
        if !channel.enabled {
            return Err(AiError::Config(format!(
                "渠道「{}」当前已停用，请在设置中启用或切换其他渠道模型",
                channel.display_name()
            )));
        }
        let provider = self.build_provider_for_channel(channel)?;
        let base_temp = self.temperature();
        let effective_temp = match temperature_cap {
            Some(cap) => base_temp.min(cap),
            None => base_temp,
        };
        let req = ChatRequest {
            model,
            messages,
            system_prompt: Some(self.effective_system_prompt(extra_system)),
            temperature: Some(effective_temp),
            max_tokens,
        };
        let mut splitter = ThinkTagSplitter::default();
        let res = provider.stream(&req, abort, &mut |ev| match ev {
            StreamEvent::Delta(chunk) => splitter.push(&chunk, on_event),
            StreamEvent::ReasoningDelta(r) => on_event(StreamEvent::ReasoningDelta(r)),
            StreamEvent::Done(usage) => {
                splitter.finish(on_event);
                on_event(StreamEvent::Done(usage));
            }
        });
        splitter.finish(on_event);
        res
    }

    /// Run a live connectivity test against a specific channel (with optional model override).
    pub fn probe_channel(
        &self,
        channel_id: &str,
        model_override: Option<&str>,
        abort: &AbortHandle,
    ) -> Result<ProbeResult, AiError> {
        let ch = self
            .prefs
            .channel(channel_id)
            .ok_or_else(|| AiError::Config("未找到要测试的 AI 渠道".into()))?;
        let provider = self.build_provider_for_channel(ch)?;
        let model = model_override
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .map(str::to_owned)
            .or_else(|| {
                if self.prefs.primary_channel_id == ch.id
                    && !self.prefs.primary_model.trim().is_empty()
                {
                    Some(self.prefs.primary_model.trim().to_owned())
                } else {
                    None
                }
            })
            .or_else(|| ch.models.first().cloned())
            .unwrap_or_else(|| ch.preset.default_model().to_owned());
        provider.probe(&model, abort)
    }

    /// Fetch the live list of available models from a specific channel.
    pub fn list_models_for_channel(
        &self,
        channel_id: &str,
        abort: &AbortHandle,
    ) -> Result<Vec<String>, AiError> {
        let ch = self
            .prefs
            .channel(channel_id)
            .ok_or_else(|| AiError::Config("未找到对应的 AI 渠道".into()))?;
        let provider = self.build_provider_for_channel(ch)?;
        provider.list_models(abort)
    }

    /// Run a live connectivity test against the currently configured primary channel & model.
    pub fn probe(&self, abort: &AbortHandle) -> Result<ProbeResult, AiError> {
        let (ch, model) = self
            .prefs
            .resolved_primary()
            .ok_or_else(|| AiError::Config("请先配置至少一个 AI 渠道".into()))?;
        self.probe_channel(&ch.id, Some(&model), abort)
    }

    /// Fetch the live list of available models from the currently configured primary channel.
    pub fn list_models(&self, abort: &AbortHandle) -> Result<Vec<String>, AiError> {
        let (ch, _) = self
            .prefs
            .resolved_primary()
            .ok_or_else(|| AiError::Config("请先配置至少一个 AI 渠道".into()))?;
        self.list_models_for_channel(&ch.id, abort)
    }
}

/// Streaming state machine that routes inline `<think>...</think>` and
/// `<thinking>...</thinking>` blocks emitted inside `StreamEvent::Delta`
/// (common on Qwen, DeepSeek, Ollama, and custom proxies) into
/// `StreamEvent::ReasoningDelta` so chain-of-thought never leaks into
/// visible replies or user documents.
#[derive(Default)]
pub struct ThinkTagSplitter {
    in_think: bool,
    pending: String,
    trim_leading_after_close: bool,
}

impl ThinkTagSplitter {
    const OPEN_TAGS: [&'static str; 2] = ["<think>", "<thinking>"];
    const CLOSE_TAGS: [&'static str; 2] = ["</think>", "</thinking>"];

    pub fn push(&mut self, chunk: &str, on_event: &mut dyn FnMut(StreamEvent)) {
        if chunk.is_empty() {
            return;
        }
        self.pending.push_str(chunk);

        loop {
            if self.trim_leading_after_close && !self.in_think {
                let trimmed_len =
                    self.pending.len() - self.pending.trim_start_matches(['\r', '\n']).len();
                if trimmed_len > 0 {
                    self.pending.drain(..trimmed_len);
                }
                if !self.pending.is_empty() {
                    self.trim_leading_after_close = false;
                }
            }

            let tags: &[&str] = if self.in_think {
                &Self::CLOSE_TAGS
            } else {
                &Self::OPEN_TAGS
            };

            let lower = self.pending.to_ascii_lowercase();
            // Find earliest complete tag match (tags are pure ASCII, so byte offsets
            // match in `self.pending` iff `pending` has same byte length; `to_ascii_lowercase`
            // preserves byte lengths 1-to-1 for every UTF-8 sequence!).
            let mut best_match: Option<(usize, usize)> = None;
            for tag in tags {
                if let Some(pos) = lower.find(tag)
                    && best_match.is_none_or(|(best_pos, _)| pos < best_pos)
                {
                    best_match = Some((pos, tag.len()));
                }
            }

            if let Some((pos, len)) = best_match {
                if pos > 0 {
                    let before = self.pending[..pos].to_owned();
                    Self::emit(self.in_think, before, on_event);
                }
                self.pending.drain(..pos + len);
                let was_in_think = self.in_think;
                self.in_think = !was_in_think;
                if was_in_think {
                    self.trim_leading_after_close = true;
                }
                continue;
            }

            // No complete tag yet: check if the tail of `pending` could be a prefix of any tag.
            let keep = Self::partial_tag_suffix_len(&lower, tags);
            let flush_len = self.pending.len().saturating_sub(keep);
            if flush_len > 0 {
                let text = self.pending[..flush_len].to_owned();
                self.pending.drain(..flush_len);
                Self::emit(self.in_think, text, on_event);
            }
            break;
        }
    }

    pub fn finish(&mut self, on_event: &mut dyn FnMut(StreamEvent)) {
        if !self.pending.is_empty() {
            let rest = std::mem::take(&mut self.pending);
            Self::emit(self.in_think, rest, on_event);
        }
        self.trim_leading_after_close = false;
    }

    fn emit(is_reasoning: bool, text: String, on_event: &mut dyn FnMut(StreamEvent)) {
        if text.is_empty() {
            return;
        }
        if is_reasoning {
            on_event(StreamEvent::ReasoningDelta(text));
        } else {
            on_event(StreamEvent::Delta(text));
        }
    }

    fn partial_tag_suffix_len(lower: &str, tags: &[&str]) -> usize {
        let mut max_keep = 0usize;
        for tag in tags {
            let max_prefix = (tag.len() - 1).min(lower.len());
            for len in (1..=max_prefix).rev() {
                if lower.is_char_boundary(lower.len() - len) && lower.ends_with(&tag[..len]) {
                    max_keep = max_keep.max(len);
                    break;
                }
            }
        }
        max_keep
    }
}

#[cfg(test)]
mod think_splitter_tests {
    use super::*;

    #[test]
    fn splits_think_tags_across_arbitrary_chunk_boundaries() {
        let mut splitter = ThinkTagSplitter::default();
        let mut content = String::new();
        let mut reasoning = String::new();
        let mut collect = |ev: StreamEvent| match ev {
            StreamEvent::Delta(s) => content.push_str(&s),
            StreamEvent::ReasoningDelta(s) => reasoning.push_str(&s),
            StreamEvent::Done(_) => {}
        };
        for chunk in ["<th", "ink>先思考一下", "细节</th", "ink>\n\n# 标题\n正文"] {
            splitter.push(chunk, &mut collect);
        }
        splitter.finish(&mut collect);
        assert_eq!(reasoning, "先思考一下细节");
        assert_eq!(content, "# 标题\n正文");
    }

    #[test]
    fn preserves_non_think_tags_like_mv_doc() {
        let mut splitter = ThinkTagSplitter::default();
        let mut content = String::new();
        let mut reasoning = String::new();
        let mut collect = |ev: StreamEvent| match ev {
            StreamEvent::Delta(s) => content.push_str(&s),
            StreamEvent::ReasoningDelta(s) => reasoning.push_str(&s),
            StreamEvent::Done(_) => {}
        };
        splitter.push("<mv_doc op=\"replace_doc\"># Hello</mv_doc>", &mut collect);
        splitter.finish(&mut collect);
        assert!(reasoning.is_empty());
        assert_eq!(content, "<mv_doc op=\"replace_doc\"># Hello</mv_doc>");
    }
}
