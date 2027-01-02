//! Static registry of curated AI provider presets.
//!
//! Adding a new provider is a single declarative [`AiProviderPreset`] entry
//! pointing at one of the built-in wire protocols ([`AiProtocol`]).

pub use crate::preferences::AiProtocol;
use crate::preferences::AiProviderPresetId;

/// Declarative metadata for a supported AI provider preset.
#[derive(Clone, Copy, Debug)]
pub struct AiProviderPreset {
    pub id: AiProviderPresetId,
    pub label_zh: &'static str,
    pub label_en: &'static str,
    pub protocol: AiProtocol,
    pub default_base_url: &'static str,
    pub default_model: &'static str,
    pub suggested_models: &'static [&'static str],
    pub requires_api_key: bool,
    pub key_placeholder: &'static str,
}

/// Curated registry of global, Chinese, and local AI providers.
pub const AI_PRESETS: &[AiProviderPreset] = &[
    AiProviderPreset {
        id: AiProviderPresetId::DeepSeek,
        label_zh: "DeepSeek",
        label_en: "DeepSeek",
        protocol: AiProtocol::OpenAiCompat,
        default_base_url: "https://api.deepseek.com/v1",
        default_model: "deepseek-chat",
        suggested_models: &["deepseek-chat", "deepseek-reasoner"],
        requires_api_key: true,
        key_placeholder: "sk-...",
    },
    AiProviderPreset {
        id: AiProviderPresetId::OpenAi,
        label_zh: "OpenAI",
        label_en: "OpenAI",
        protocol: AiProtocol::OpenAiCompat,
        default_base_url: "https://api.openai.com/v1",
        default_model: "gpt-4.1-mini",
        suggested_models: &["gpt-4.1", "gpt-4.1-mini", "gpt-4o", "o4-mini"],
        requires_api_key: true,
        key_placeholder: "sk-proj-...",
    },
    AiProviderPreset {
        id: AiProviderPresetId::Anthropic,
        label_zh: "Claude",
        label_en: "Claude",
        protocol: AiProtocol::Anthropic,
        default_base_url: "https://api.anthropic.com",
        default_model: "claude-sonnet-4-5",
        suggested_models: &[
            "claude-sonnet-4-5",
            "claude-3-7-sonnet-latest",
            "claude-3-5-haiku-latest",
        ],
        requires_api_key: true,
        key_placeholder: "sk-ant-...",
    },
    AiProviderPreset {
        id: AiProviderPresetId::Gemini,
        label_zh: "Gemini",
        label_en: "Gemini",
        protocol: AiProtocol::Gemini,
        default_base_url: "https://generativelanguage.googleapis.com/v1beta",
        default_model: "gemini-2.5-flash",
        suggested_models: &["gemini-2.5-flash", "gemini-2.5-pro", "gemini-2.0-flash"],
        requires_api_key: true,
        key_placeholder: "AIza...",
    },
    AiProviderPreset {
        id: AiProviderPresetId::Qwen,
        label_zh: "通义千问",
        label_en: "Qwen",
        protocol: AiProtocol::OpenAiCompat,
        default_base_url: "https://dashscope.aliyuncs.com/compatible-mode/v1",
        default_model: "qwen-plus",
        suggested_models: &["qwen-plus", "qwen-max", "qwen-turbo"],
        requires_api_key: true,
        key_placeholder: "sk-...",
    },
    AiProviderPreset {
        id: AiProviderPresetId::Moonshot,
        label_zh: "Kimi",
        label_en: "Kimi",
        protocol: AiProtocol::OpenAiCompat,
        default_base_url: "https://api.moonshot.cn/v1",
        default_model: "kimi-k2-0711-preview",
        suggested_models: &["kimi-k2-0711-preview", "moonshot-v1-8k", "moonshot-v1-32k"],
        requires_api_key: true,
        key_placeholder: "sk-...",
    },
    AiProviderPreset {
        id: AiProviderPresetId::OpenRouter,
        label_zh: "OpenRouter",
        label_en: "OpenRouter",
        protocol: AiProtocol::OpenAiCompat,
        default_base_url: "https://openrouter.ai/api/v1",
        default_model: "anthropic/claude-sonnet-4",
        suggested_models: &[
            "anthropic/claude-sonnet-4",
            "openai/gpt-4.1-mini",
            "google/gemini-2.5-flash",
        ],
        requires_api_key: true,
        key_placeholder: "sk-or-...",
    },
    AiProviderPreset {
        id: AiProviderPresetId::AiApiNetwork,
        label_zh: "AI API (aiapi.network)",
        label_en: "AI API (aiapi.network)",
        protocol: AiProtocol::OpenAiCompat,
        default_base_url: "https://api.aiapi.network/v1",
        default_model: "gpt-6.1-terra",
        suggested_models: &["gpt-6.1-terra", "glm-5.3-flash"],
        requires_api_key: true,
        key_placeholder: "aiapi_...",
    },
    AiProviderPreset {
        id: AiProviderPresetId::Ollama,
        label_zh: "Ollama 本地",
        label_en: "Ollama Local",
        protocol: AiProtocol::OpenAiCompat,
        default_base_url: "http://127.0.0.1:11434/v1",
        default_model: "qwen2.5:7b",
        suggested_models: &["qwen2.5:7b", "deepseek-r1:8b", "llama3.2"],
        requires_api_key: false,
        key_placeholder: "本地服务通常无需填写",
    },
    AiProviderPreset {
        id: AiProviderPresetId::ClaudeCli,
        label_zh: "Claude Code CLI",
        label_en: "Claude Code CLI",
        protocol: AiProtocol::LocalCli,
        default_base_url: "",
        default_model: crate::preferences::LOCAL_CLI_DEFAULT_MODEL,
        suggested_models: &[
            crate::preferences::LOCAL_CLI_DEFAULT_MODEL,
            "claude-sonnet-4-5",
            "claude-opus-4-1",
            "claude-haiku-4-5",
        ],
        requires_api_key: false,
        key_placeholder: "",
    },
    AiProviderPreset {
        id: AiProviderPresetId::CodexCli,
        label_zh: "Codex CLI",
        label_en: "Codex CLI",
        protocol: AiProtocol::LocalCli,
        default_base_url: "",
        default_model: crate::preferences::LOCAL_CLI_DEFAULT_MODEL,
        suggested_models: &[
            crate::preferences::LOCAL_CLI_DEFAULT_MODEL,
            "gpt-5.4",
            "gpt-5.3-codex",
            "o4-mini",
        ],
        requires_api_key: false,
        key_placeholder: "",
    },
    AiProviderPreset {
        id: AiProviderPresetId::GeminiCli,
        label_zh: "Gemini CLI",
        label_en: "Gemini CLI",
        protocol: AiProtocol::LocalCli,
        default_base_url: "",
        default_model: crate::preferences::LOCAL_CLI_DEFAULT_MODEL,
        suggested_models: &[
            crate::preferences::LOCAL_CLI_DEFAULT_MODEL,
            "gemini-2.5-pro",
            "gemini-2.5-flash",
        ],
        requires_api_key: false,
        key_placeholder: "",
    },
    AiProviderPreset {
        id: AiProviderPresetId::AntigravityCli,
        label_zh: "Antigravity CLI",
        label_en: "Antigravity CLI",
        protocol: AiProtocol::LocalCli,
        default_base_url: "",
        default_model: crate::preferences::LOCAL_CLI_DEFAULT_MODEL,
        suggested_models: &[crate::preferences::LOCAL_CLI_DEFAULT_MODEL],
        requires_api_key: false,
        key_placeholder: "",
    },
    AiProviderPreset {
        id: AiProviderPresetId::OpenCodeCli,
        label_zh: "OpenCode CLI",
        label_en: "OpenCode CLI",
        protocol: AiProtocol::LocalCli,
        default_base_url: "",
        default_model: crate::preferences::LOCAL_CLI_DEFAULT_MODEL,
        suggested_models: &[crate::preferences::LOCAL_CLI_DEFAULT_MODEL],
        requires_api_key: false,
        key_placeholder: "",
    },
    AiProviderPreset {
        id: AiProviderPresetId::Custom,
        label_zh: "自定义兼容",
        label_en: "Custom OpenAI",
        protocol: AiProtocol::OpenAiCompat,
        default_base_url: "https://api.openai.com/v1",
        default_model: "gpt-4.1-mini",
        suggested_models: &["gpt-4.1-mini"],
        requires_api_key: false,
        key_placeholder: "sk-...（本地代理可留空）",
    },
];

/// Look up a preset definition by its persisted [`AiProviderPresetId`].
pub fn ai_preset(id: AiProviderPresetId) -> &'static AiProviderPreset {
    AI_PRESETS
        .iter()
        .find(|p| p.id == id)
        .unwrap_or(&AI_PRESETS[0])
}
