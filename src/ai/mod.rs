//! MarkVerse pure-Rust multi-provider AI streaming engine.
//!
//! - Strategy [`AiProvider`] adapters for OpenAI-compatible (OpenAI, DeepSeek,
//!   Qwen, Kimi, OpenRouter, Ollama, Custom), Anthropic Claude, and Google Gemini.
//! - Cooperative cancellation via [`AbortHandle`].
//! - Per-provider API key resolution through [`crate::secrets::SecretStore`]
//!   (never stored in plain `appearance.conf`).
//! - Bounded, transparent context assembly in [`context`].

pub mod chat;
pub mod context;
pub mod inline;
pub mod prompt;
pub mod protocol;
pub mod provider;
pub mod registry;
pub mod sse;

pub use chat::{ChatAttachment, ChatConversation, ChatTurn, extract_insertable_markdown};
pub use context::{ContextBudget, ContextItem, ContextKind, assemble_context_block};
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

use crate::{
    preferences::AiPreferences,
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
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
        let custom = self.prefs.base_url.trim();
        if !custom.is_empty() {
            custom.to_owned()
        } else {
            ai_preset(self.prefs.preset).default_base_url.to_owned()
        }
    }

    pub fn effective_model(&self, fast: bool) -> String {
        if fast {
            let f = self.prefs.fast_model.trim();
            if !f.is_empty() {
                return f.to_owned();
            }
        }
        let m = self.prefs.model.trim();
        if !m.is_empty() {
            m.to_owned()
        } else {
            ai_preset(self.prefs.preset).default_model.to_owned()
        }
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

    pub fn build_provider(&self) -> Result<HttpAiProvider, AiError> {
        if !self.prefs.enabled {
            return Err(AiError::Disabled);
        }
        let preset = ai_preset(self.prefs.preset);
        let key_name = ai_api_key_secret_name(preset.id.as_str());
        let api_key = self.secrets.get(&key_name).map_err(AiError::Config)?;
        Ok(HttpAiProvider {
            protocol: preset.protocol,
            base_url: self.effective_base_url(),
            api_key,
            requires_api_key: preset.requires_api_key,
        })
    }

    /// Stream a chat request using the configured provider, model, and temperature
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
        let provider = self.build_provider()?;
        let base_temp = self.temperature();
        let effective_temp = match temperature_cap {
            Some(cap) => base_temp.min(cap),
            None => base_temp,
        };
        let req = ChatRequest {
            model: self.effective_model(fast_model),
            messages,
            system_prompt: Some(self.effective_system_prompt(extra_system)),
            temperature: Some(effective_temp),
            max_tokens,
        };
        provider.stream(&req, abort, on_event)
    }

    /// Run a live connectivity test against the currently configured provider & primary model.
    pub fn probe(&self, abort: &AbortHandle) -> Result<ProbeResult, AiError> {
        let provider = self.build_provider()?;
        let model = self.effective_model(false);
        provider.probe(&model, abort)
    }

    /// Fetch the live list of available models from the currently configured provider.
    pub fn list_models(&self, abort: &AbortHandle) -> Result<Vec<String>, AiError> {
        let provider = self.build_provider()?;
        provider.list_models(abort)
    }
}
