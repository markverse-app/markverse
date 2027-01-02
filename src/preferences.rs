//! Versioned, bounded settings; native migration uses a separate settings file.
use crate::storage::{self, FileSnapshot};
use std::{collections::BTreeMap, io, path::PathBuf, sync::Arc};

/// Canonical descriptor for a user-customizable workbench shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShortcutSpec {
    pub id: &'static str,
    pub default_win: &'static str,
    pub default_mac: &'static str,
}

impl ShortcutSpec {
    pub const fn platform_default(self) -> &'static str {
        if cfg!(target_os = "macos") {
            self.default_mac
        } else {
            self.default_win
        }
    }
}

/// All workbench shortcuts that users can customize in Settings → Shortcuts.
pub const CUSTOMIZABLE_SHORTCUTS: &[ShortcutSpec] = &[
    ShortcutSpec {
        id: "new_doc",
        default_win: "ctrl-n",
        default_mac: "cmd-n",
    },
    ShortcutSpec {
        id: "open_doc",
        default_win: "ctrl-o",
        default_mac: "cmd-o",
    },
    ShortcutSpec {
        id: "save_doc",
        default_win: "ctrl-s",
        default_mac: "cmd-s",
    },
    ShortcutSpec {
        id: "close_doc",
        default_win: "ctrl-w",
        default_mac: "cmd-w",
    },
    ShortcutSpec {
        id: "command_palette",
        default_win: "ctrl-p",
        default_mac: "cmd-p",
    },
    ShortcutSpec {
        id: "folder_search",
        default_win: "ctrl-shift-f",
        default_mac: "cmd-shift-f",
    },
    ShortcutSpec {
        id: "toggle_sidebar",
        default_win: "ctrl-\\",
        default_mac: "cmd-\\",
    },
    ShortcutSpec {
        id: "ai_drawer",
        default_win: "ctrl-j",
        default_mac: "cmd-j",
    },
    ShortcutSpec {
        id: "find_replace",
        default_win: "ctrl-f",
        default_mac: "cmd-f",
    },
    ShortcutSpec {
        id: "settings",
        default_win: "ctrl-,",
        default_mac: "cmd-,",
    },
    ShortcutSpec {
        id: "toggle_source",
        default_win: "ctrl-shift-m",
        default_mac: "cmd-shift-m",
    },
    ShortcutSpec {
        id: "export_html",
        default_win: "ctrl-shift-e",
        default_mac: "cmd-shift-e",
    },
    ShortcutSpec {
        id: "paragraph_focus",
        default_win: "f8",
        default_mac: "f8",
    },
    ShortcutSpec {
        id: "typewriter",
        default_win: "f9",
        default_mac: "f9",
    },
    ShortcutSpec {
        id: "quit",
        default_win: "ctrl-q",
        default_mac: "cmd-q",
    },
];

pub fn default_shortcut_binding(id: &str) -> Option<&'static str> {
    CUSTOMIZABLE_SHORTCUTS
        .iter()
        .find(|s| s.id == id)
        .map(|s| s.platform_default())
}

pub fn valid_shortcut_binding(raw: &str) -> bool {
    let s = raw.trim();
    !s.is_empty() && s.len() <= 40 && s.bytes().all(|b| b.is_ascii_graphic()) && !s.contains('=')
}

/// Format a GPUI keystroke string (e.g. `"ctrl-shift-m"`, `"cmd-\\"`, `"f8"`)
/// into a human-friendly keycap label (`"Ctrl+Shift+M"` or `"⇧⌘M"`).
pub fn format_shortcut_display(binding: &str) -> String {
    let is_mac = cfg!(target_os = "macos");
    let parts: Vec<&str> = binding.split('-').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return binding.to_owned();
    }
    // Handle trailing `-` key (e.g. `ctrl--` splits into `["ctrl"]` if filtered blindly).
    let raw_ends_with_minus = binding.ends_with("--");
    let mut mods = Vec::new();
    let mut key_str = if raw_ends_with_minus {
        "-".to_owned()
    } else {
        String::new()
    };
    let split_len = if raw_ends_with_minus {
        parts.len()
    } else {
        parts.len().saturating_sub(1)
    };
    for &part in &parts[..split_len] {
        match part {
            "cmd" => mods.push(if is_mac { "⌘" } else { "Super" }),
            "ctrl" => mods.push(if is_mac { "⌃" } else { "Ctrl" }),
            "alt" => mods.push(if is_mac { "⌥" } else { "Alt" }),
            "shift" => mods.push(if is_mac { "⇧" } else { "Shift" }),
            _ => {}
        }
    }
    if !raw_ends_with_minus && let Some(&last) = parts.last() {
        key_str = match last {
            "space" => "Space".into(),
            "enter" => if is_mac { "↩" } else { "Enter" }.into(),
            "tab" => if is_mac { "⇥" } else { "Tab" }.into(),
            "backspace" => if is_mac { "⌫" } else { "Backspace" }.into(),
            "delete" => if is_mac { "⌦" } else { "Del" }.into(),
            "pageup" => "PgUp".into(),
            "pagedown" => "PgDn".into(),
            "home" => "Home".into(),
            "end" => "End".into(),
            "up" => "↑".into(),
            "down" => "↓".into(),
            "left" => "←".into(),
            "right" => "→".into(),
            other if other.len() == 1 => other.to_ascii_uppercase(),
            other if other.starts_with('f') && other[1..].chars().all(|c| c.is_ascii_digit()) => {
                other.to_ascii_uppercase()
            }
            other => other.to_owned(),
        };
    }
    if is_mac {
        format!("{}{key_str}", mods.join(""))
    } else if mods.is_empty() {
        key_str
    } else {
        format!("{}+{key_str}", mods.join("+"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppearanceMode {
    Light,
    Dark,
    System,
}

impl AppearanceMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::System => "system",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            "system" => Some(Self::System),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProseFont {
    System,
    Serif,
    Mono,
}

impl ProseFont {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Serif => "serif",
            Self::Mono => "mono",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "system" => Some(Self::System),
            "serif" => Some(Self::Serif),
            "mono" => Some(Self::Mono),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiLanguage {
    ZhCn,
    ZhTw,
    En,
    Ja,
    Ko,
}

impl UiLanguage {
    pub const ALL: [Self; 5] = [Self::ZhCn, Self::ZhTw, Self::En, Self::Ja, Self::Ko];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::ZhTw => "zh-TW",
            Self::En => "en",
            Self::Ja => "ja",
            Self::Ko => "ko",
        }
    }

    pub fn native_name(self) -> &'static str {
        match self {
            Self::ZhCn => "简体中文",
            Self::ZhTw => "繁體中文",
            Self::En => "English",
            Self::Ja => "日本語",
            Self::Ko => "한국어",
        }
    }

    pub fn html_lang(self) -> &'static str {
        self.as_str()
    }

    pub fn parse(s: &str) -> Option<Self> {
        let normalized = s.trim().replace('_', "-").to_ascii_lowercase();
        match normalized.as_str() {
            "zh-cn" | "zh-hans" | "zh-sg" | "zh" => Some(Self::ZhCn),
            "zh-tw" | "zh-hant" | "zh-hk" | "zh-mo" => Some(Self::ZhTw),
            "en" | "en-us" | "en-gb" => Some(Self::En),
            "ja" | "ja-jp" => Some(Self::Ja),
            "ko" | "ko-kr" => Some(Self::Ko),
            _ if normalized.starts_with("zh-hant-")
                || normalized.starts_with("zh-tw-")
                || normalized.starts_with("zh-hk-")
                || normalized.starts_with("zh-mo-") =>
            {
                Some(Self::ZhTw)
            }
            _ if normalized.starts_with("zh-hans-")
                || normalized.starts_with("zh-cn-")
                || normalized.starts_with("zh-sg-") =>
            {
                Some(Self::ZhCn)
            }
            _ if normalized.starts_with("en-") => Some(Self::En),
            _ if normalized.starts_with("ja-") => Some(Self::Ja),
            _ if normalized.starts_with("ko-") => Some(Self::Ko),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineEndingPref {
    Auto,
    Lf,
    Crlf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum StartupBehavior {
    #[default]
    RestoreSession,
    BlankPage,
}

impl StartupBehavior {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RestoreSession => "restore",
            Self::BlankPage => "blank",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "restore" => Some(Self::RestoreSession),
            "blank" => Some(Self::BlankPage),
            _ => None,
        }
    }
}

/// Default global summon/hide hotkey (`Ctrl+Alt+M` on Windows/Linux, `⌃⌥M` on macOS).
pub const DEFAULT_GLOBAL_HOTKEY: &str = "ctrl-alt-m";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CloseBehavior {
    #[default]
    Quit,
    Minimize,
}

impl CloseBehavior {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Quit => "quit",
            Self::Minimize => "minimize",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "quit" => Some(Self::Quit),
            "minimize" => Some(Self::Minimize),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ExternalChangePolicy {
    #[default]
    Prompt,
    AutoReload,
}

impl ExternalChangePolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Prompt => "prompt",
            Self::AutoReload => "auto_reload",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "prompt" => Some(Self::Prompt),
            "auto_reload" => Some(Self::AutoReload),
            _ => None,
        }
    }
}

impl LineEndingPref {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Lf => "lf",
            Self::Crlf => "crlf",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "auto" => Some(Self::Auto),
            "lf" => Some(Self::Lf),
            "crlf" => Some(Self::Crlf),
            _ => None,
        }
    }
    /// Apply the user's line-ending preference on save.
    ///
    /// Existing files (`is_new_file == false`) always keep their original line
    /// endings byte-for-byte; only brand-new files apply `Lf` / `Crlf`.
    pub fn resolve_for_save(
        self,
        source: std::sync::Arc<str>,
        is_new_file: bool,
    ) -> std::sync::Arc<str> {
        if !is_new_file {
            return source;
        }
        match self {
            Self::Auto => source,
            Self::Lf => {
                if source.contains("\r\n") {
                    std::sync::Arc::from(source.replace("\r\n", "\n"))
                } else {
                    source
                }
            }
            Self::Crlf => {
                let converted = source.replace("\r\n", "\n").replace('\n', "\r\n");
                if converted == source.as_ref() {
                    source
                } else {
                    std::sync::Arc::from(converted)
                }
            }
        }
    }
    /// Preferred EOL sequence when scaffolding a brand-new file on disk.
    pub fn new_file_eol(self) -> &'static str {
        match self {
            Self::Crlf => "\r\n",
            Self::Lf | Self::Auto => "\n",
        }
    }
}

pub const DEFAULT_PICGO_SERVER_URL: &str = "http://127.0.0.1:36677/upload";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageStorageMode {
    Local,
    S3,
    PicGo,
}

impl ImageStorageMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::S3 => "s3",
            Self::PicGo => "picgo",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "local" => Some(Self::Local),
            "s3" => Some(Self::S3),
            "picgo" => Some(Self::PicGo),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalImageLayout {
    /// `./assets/` relative to the active Markdown document.
    AdjacentAssets,
    /// `./{doc_stem}.assets/` relative to the active Markdown document.
    DocumentAssets,
    /// `./assets/{YYYY}/{MM}/` grouped by year and month.
    DateSubdir,
    /// User-configured absolute or relative directory (supports `{doc}` / `{YYYY}` / `{MM}` / `{DD}`).
    CustomDir,
}

impl LocalImageLayout {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AdjacentAssets => "adjacent",
            Self::DocumentAssets => "document",
            Self::DateSubdir => "date",
            Self::CustomDir => "custom",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "adjacent" => Some(Self::AdjacentAssets),
            "document" => Some(Self::DocumentAssets),
            "date" | "date-subdir" => Some(Self::DateSubdir),
            "custom" => Some(Self::CustomDir),
            _ => None,
        }
    }
}

/// Naming strategy for saved image filenames (extensible for both local and S3 backends).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageNamingRule {
    /// `{YYYYMMDD}-{sha256_8}.{ext}` (default, content-deduplicated).
    DateHash,
    /// RFC 4122 random UUID v4 `{uuid}.{ext}`.
    Uuid,
    /// Keep original filename (sanitized, collision-safe suffix if contents differ).
    OriginalName,
    /// `{YYYYMMDD}-{HHMMSS}-{sha256_4}.{ext}` precise timestamp.
    Timestamp,
    /// `{doc_stem}-{sha256_8}.{ext}` prefixed by the active document name.
    DocPrefix,
}

impl ImageNamingRule {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DateHash => "date-hash",
            Self::Uuid => "uuid",
            Self::OriginalName => "original",
            Self::Timestamp => "timestamp",
            Self::DocPrefix => "doc-prefix",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "date-hash" => Some(Self::DateHash),
            "uuid" => Some(Self::Uuid),
            "original" => Some(Self::OriginalName),
            "timestamp" => Some(Self::Timestamp),
            "doc-prefix" => Some(Self::DocPrefix),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum S3PresetId {
    CloudflareR2,
    AliyunOss,
    TencentCos,
    AwsS3,
    MinioCustom,
}

impl S3PresetId {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::CloudflareR2 => "r2",
            Self::AliyunOss => "oss",
            Self::TencentCos => "cos",
            Self::AwsS3 => "aws",
            Self::MinioCustom => "minio",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "r2" => Some(Self::CloudflareR2),
            "oss" => Some(Self::AliyunOss),
            "cos" => Some(Self::TencentCos),
            "aws" => Some(Self::AwsS3),
            "minio" | "custom" => Some(Self::MinioCustom),
            _ => None,
        }
    }
}

/// Non-secret S3-compatible object storage configuration.
/// The `Secret Access Key` is stored separately in [`crate::secrets::SecretStore`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct S3Config {
    pub preset: S3PresetId,
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub path_prefix: String,
    pub public_domain: String,
    pub access_key_id: String,
    pub force_path_style: bool,
    pub fallback_to_local: bool,
}

impl Default for S3Config {
    fn default() -> Self {
        Self {
            preset: S3PresetId::CloudflareR2,
            endpoint: String::new(),
            region: "auto".into(),
            bucket: String::new(),
            path_prefix: "markverse/{YYYY}/{MM}/".into(),
            public_domain: String::new(),
            access_key_id: String::new(),
            force_path_style: true,
            fallback_to_local: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaPreferences {
    pub storage: ImageStorageMode,
    pub local_layout: LocalImageLayout,
    pub local_custom_dir: String,
    pub naming: ImageNamingRule,
    /// Load HTTPS remote images in prose automatically (with local LRU disk cache).
    pub load_remote_images: bool,
    pub s3: S3Config,
    /// PicGo / PicList local HTTP server upload endpoint (default `http://127.0.0.1:36677/upload`).
    pub picgo_server_url: String,
}

impl Default for MediaPreferences {
    fn default() -> Self {
        Self {
            storage: ImageStorageMode::Local,
            local_layout: LocalImageLayout::AdjacentAssets,
            local_custom_dir: String::new(),
            naming: ImageNamingRule::DateHash,
            load_remote_images: false,
            s3: S3Config::default(),
            picgo_server_url: DEFAULT_PICGO_SERVER_URL.to_owned(),
        }
    }
}

/// Wire protocol family spoken by an AI endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AiProtocol {
    /// OpenAI Chat Completions SSE (`POST /chat/completions`).
    OpenAiCompat,
    /// OpenAI Responses API SSE (`POST /responses`).
    OpenAiResponses,
    /// Anthropic Messages API SSE (`POST /v1/messages`).
    Anthropic,
    /// Google Gemini Generative Language API SSE (`POST /models/{model}:streamGenerateContent?alt=sse`).
    Gemini,
    /// Local CLI agent subprocess streaming NDJSON (`claude`, `codex`, `gemini`, `opencode`).
    LocalCli,
}

impl AiProtocol {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OpenAiCompat => "openai-compat",
            Self::OpenAiResponses => "openai-responses",
            Self::Anthropic => "anthropic",
            Self::Gemini => "gemini",
            Self::LocalCli => "local-cli",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "openai" | "openai-compat" | "openai_compat" | "chat" | "chat/completions" => {
                Some(Self::OpenAiCompat)
            }
            "openai-responses" | "openai_responses" | "responses" => Some(Self::OpenAiResponses),
            "anthropic" | "claude" | "messages" => Some(Self::Anthropic),
            "gemini" | "google" => Some(Self::Gemini),
            "local-cli" | "local_cli" | "cli" => Some(Self::LocalCli),
            _ => None,
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::OpenAiCompat => "/chat/completions",
            Self::OpenAiResponses => "/responses",
            Self::Anthropic => "/messages",
            Self::Gemini => "Gemini",
            Self::LocalCli => "CLI",
        }
    }

    pub fn badge_label(self) -> &'static str {
        match self {
            Self::OpenAiCompat => "OpenAI /chat/completions",
            Self::OpenAiResponses => "OpenAI /responses",
            Self::Anthropic => "Anthropic /messages",
            Self::Gemini => "Gemini :streamGenerateContent",
            Self::LocalCli => "Local CLI",
        }
    }

    /// Preview of the exact request URL that will be called for `base_url`.
    pub fn preview_endpoint_url(self, base_url: &str) -> String {
        let base = base_url.trim().trim_end_matches('/');
        match self {
            Self::OpenAiCompat => {
                if base.ends_with("/chat/completions") {
                    base.to_owned()
                } else {
                    format!("{base}/chat/completions")
                }
            }
            Self::OpenAiResponses => {
                if base.ends_with("/responses") {
                    base.to_owned()
                } else {
                    format!("{base}/responses")
                }
            }
            Self::Anthropic => {
                if base.ends_with("/messages") {
                    base.to_owned()
                } else if base.ends_with("/v1") {
                    format!("{base}/messages")
                } else {
                    format!("{base}/v1/messages")
                }
            }
            Self::Gemini => format!("{base}/models/{{model}}:streamGenerateContent"),
            Self::LocalCli => "local-cli".to_owned(),
        }
    }
}

/// Sentinel model ID for Local CLI channels meaning "omit `--model` and follow the CLI's own
/// configured default (e.g. managed by `ccs` or `magpie`)".
pub const LOCAL_CLI_DEFAULT_MODEL: &str = "default";

/// Curated AI provider preset identifiers (non-secret; API keys live in [`crate::secrets::SecretStore`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AiProviderPresetId {
    DeepSeek,
    OpenAi,
    Anthropic,
    Gemini,
    Qwen,
    Moonshot,
    OpenRouter,
    AiApiNetwork,
    Ollama,
    ClaudeCli,
    CodexCli,
    GeminiCli,
    AntigravityCli,
    OpenCodeCli,
    Custom,
}

impl AiProviderPresetId {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DeepSeek => "deepseek",
            Self::OpenAi => "openai",
            Self::Anthropic => "anthropic",
            Self::Gemini => "gemini",
            Self::Qwen => "qwen",
            Self::Moonshot => "moonshot",
            Self::OpenRouter => "openrouter",
            Self::AiApiNetwork => "aiapi-network",
            Self::Ollama => "ollama",
            Self::ClaudeCli => "claude-cli",
            Self::CodexCli => "codex-cli",
            Self::GeminiCli => "gemini-cli",
            Self::AntigravityCli => "antigravity-cli",
            Self::OpenCodeCli => "opencode-cli",
            Self::Custom => "custom",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "deepseek" => Some(Self::DeepSeek),
            "openai" => Some(Self::OpenAi),
            "anthropic" | "claude" => Some(Self::Anthropic),
            "gemini" | "google" => Some(Self::Gemini),
            "qwen" | "dashscope" => Some(Self::Qwen),
            "moonshot" | "kimi" => Some(Self::Moonshot),
            "openrouter" => Some(Self::OpenRouter),
            "aiapi-network" => Some(Self::AiApiNetwork),
            "ollama" | "local" => Some(Self::Ollama),
            "claude-cli" | "claude_cli" => Some(Self::ClaudeCli),
            "codex-cli" | "codex_cli" => Some(Self::CodexCli),
            "gemini-cli" | "gemini_cli" => Some(Self::GeminiCli),
            "antigravity-cli" | "antigravity_cli" | "agy" => Some(Self::AntigravityCli),
            "opencode-cli" | "opencode_cli" => Some(Self::OpenCodeCli),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }

    pub fn is_local_cli(self) -> bool {
        matches!(
            self,
            Self::ClaudeCli
                | Self::CodexCli
                | Self::GeminiCli
                | Self::AntigravityCli
                | Self::OpenCodeCli
        )
    }

    pub fn default_cli_command(self) -> Option<&'static str> {
        match self {
            Self::ClaudeCli => Some("claude"),
            Self::CodexCli => Some("codex"),
            Self::GeminiCli => Some("gemini"),
            Self::AntigravityCli => Some("agy"),
            Self::OpenCodeCli => Some("opencode"),
            _ => None,
        }
    }

    /// Embedded SVG icon name (`assets/icons/<name>.svg`) representing this provider.
    pub fn icon_name(self) -> &'static str {
        match self {
            Self::DeepSeek => "ai-deepseek",
            Self::OpenAi => "ai-openai",
            Self::Anthropic => "ai-claude",
            Self::Gemini => "ai-gemini",
            Self::Qwen => "ai-qwen",
            Self::Moonshot => "ai-kimi",
            Self::OpenRouter => "ai-openrouter",
            Self::AiApiNetwork => "ai-aiapi-network",
            Self::Ollama => "ai-ollama",
            Self::ClaudeCli => "ai-claude-cli",
            Self::CodexCli => "ai-codex-cli",
            Self::GeminiCli => "ai-gemini-cli",
            Self::AntigravityCli => "ai-antigravity-cli",
            Self::OpenCodeCli => "ai-opencode-cli",
            Self::Custom => "ai-custom",
        }
    }

    pub fn default_protocol(self) -> AiProtocol {
        match self {
            Self::Anthropic => AiProtocol::Anthropic,
            Self::Gemini => AiProtocol::Gemini,
            Self::ClaudeCli
            | Self::CodexCli
            | Self::GeminiCli
            | Self::AntigravityCli
            | Self::OpenCodeCli => AiProtocol::LocalCli,
            _ => AiProtocol::OpenAiCompat,
        }
    }

    pub fn default_base_url(self) -> &'static str {
        match self {
            Self::DeepSeek => "https://api.deepseek.com/v1",
            Self::OpenAi => "https://api.openai.com/v1",
            Self::Anthropic => "https://api.anthropic.com",
            Self::Gemini => "https://generativelanguage.googleapis.com/v1beta",
            Self::Qwen => "https://dashscope.aliyuncs.com/compatible-mode/v1",
            Self::Moonshot => "https://api.moonshot.cn/v1",
            Self::OpenRouter => "https://openrouter.ai/api/v1",
            Self::AiApiNetwork => "https://api.aiapi.network/v1",
            Self::Ollama => "http://127.0.0.1:11434/v1",
            Self::ClaudeCli
            | Self::CodexCli
            | Self::GeminiCli
            | Self::AntigravityCli
            | Self::OpenCodeCli => "",
            Self::Custom => "https://api.openai.com/v1",
        }
    }

    pub fn default_model(self) -> &'static str {
        match self {
            Self::DeepSeek => "deepseek-chat",
            Self::OpenAi => "gpt-4.1-mini",
            Self::Anthropic => "claude-sonnet-4-5",
            Self::Gemini => "gemini-2.5-flash",
            Self::Qwen => "qwen-plus",
            Self::Moonshot => "kimi-k2-0711-preview",
            Self::OpenRouter => "anthropic/claude-sonnet-4",
            Self::AiApiNetwork => "gpt-6.1-terra",
            Self::Ollama => "qwen2.5:7b",
            Self::ClaudeCli
            | Self::CodexCli
            | Self::GeminiCli
            | Self::AntigravityCli
            | Self::OpenCodeCli => LOCAL_CLI_DEFAULT_MODEL,
            Self::Custom => "gpt-4.1-mini",
        }
    }

    pub fn default_display_name(self) -> &'static str {
        match self {
            Self::DeepSeek => "DeepSeek",
            Self::OpenAi => "OpenAI",
            Self::Anthropic => "Claude",
            Self::Gemini => "Gemini",
            Self::Qwen => "通义千问",
            Self::Moonshot => "Kimi",
            Self::OpenRouter => "OpenRouter",
            Self::AiApiNetwork => "AI API (aiapi.network)",
            Self::Ollama => "Ollama 本地",
            Self::ClaudeCli => "Claude Code CLI",
            Self::CodexCli => "Codex CLI",
            Self::GeminiCli => "Gemini CLI",
            Self::AntigravityCli => "Antigravity CLI",
            Self::OpenCodeCli => "OpenCode CLI",
            Self::Custom => "自定义兼容",
        }
    }

    pub fn requires_api_key_by_default(self) -> bool {
        !matches!(
            self,
            Self::Ollama
                | Self::Custom
                | Self::ClaudeCli
                | Self::CodexCli
                | Self::GeminiCli
                | Self::AntigravityCli
                | Self::OpenCodeCli
        )
    }
}

/// Maximum number of AI channels persisted in `appearance.conf`.
pub const MAX_AI_CHANNELS: usize = 24;
/// Maximum number of selected models persisted per AI channel.
pub const MAX_AI_MODELS_PER_CHANNEL: usize = 64;

/// Single AI channel configuration (API key stored independently in OS Keyring under
/// `ai.<id>.api_key`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiChannelConfig {
    /// Stable ASCII identifier used for bindings and Keyring isolation.
    pub id: String,
    /// User-editable display name shown in Settings and the AI drawer switcher.
    pub name: String,
    /// Curated provider preset origin.
    pub preset: AiProviderPresetId,
    /// Wire protocol spoken by this channel.
    pub protocol: AiProtocol,
    /// Optional override for the base URL (empty = preset default).
    pub base_url: String,
    /// Whether this channel is enabled and selectable for chat/inline assistance.
    pub enabled: bool,
    /// User-curated list of enabled model IDs for this channel (persisted).
    pub models: Vec<String>,
}

impl AiChannelConfig {
    pub fn from_preset(
        id: impl Into<String>,
        name: impl Into<String>,
        preset: AiProviderPresetId,
    ) -> Self {
        let models = if preset.is_local_cli() {
            vec![LOCAL_CLI_DEFAULT_MODEL.to_owned()]
        } else {
            Vec::new()
        };
        Self {
            id: id.into(),
            name: name.into(),
            preset,
            protocol: preset.default_protocol(),
            base_url: String::new(),
            enabled: true,
            models,
        }
    }

    pub fn is_local_cli(&self) -> bool {
        self.protocol == AiProtocol::LocalCli || self.preset.is_local_cli()
    }

    /// Effective CLI binary name or user-overridden executable path for Local CLI channels.
    /// Reuses `base_url` as the optional path override to stay backwards-compatible with
    /// existing `appearance.conf` schemas.
    pub fn effective_cli_command(&self) -> &str {
        let trimmed = self.base_url.trim();
        if trimmed.is_empty() {
            self.preset.default_cli_command().unwrap_or("claude")
        } else {
            trimmed
        }
    }

    pub fn display_name(&self) -> &str {
        let trimmed = self.name.trim();
        if trimmed.is_empty() {
            self.preset.default_display_name()
        } else {
            trimmed
        }
    }

    pub fn effective_base_url(&self) -> &str {
        let trimmed = self.base_url.trim();
        if trimmed.is_empty() {
            self.preset.default_base_url()
        } else {
            trimmed
        }
    }

    pub fn is_local_endpoint(&self) -> bool {
        if self.is_local_cli() {
            return true;
        }
        let url = self.effective_base_url().to_ascii_lowercase();
        url.starts_with("http://127.0.0.1")
            || url.starts_with("http://localhost")
            || url.starts_with("http://[::1]")
            || url.starts_with("https://127.0.0.1")
            || url.starts_with("https://localhost")
    }

    pub fn requires_api_key(&self) -> bool {
        !self.is_local_cli()
            && self.preset.requires_api_key_by_default()
            && !self.is_local_endpoint()
    }

    pub fn has_model(&self, model: &str) -> bool {
        let trimmed = model.trim();
        self.models.iter().any(|m| m == trimmed)
    }

    pub fn add_model(&mut self, model: &str) -> bool {
        let trimmed = sanitize_setting_str(model);
        if trimmed.is_empty()
            || self.models.len() >= MAX_AI_MODELS_PER_CHANNEL
            || self.models.iter().any(|m| m == &trimmed)
        {
            return false;
        }
        self.models.push(trimmed);
        true
    }

    pub fn remove_model(&mut self, model: &str) -> bool {
        let before = self.models.len();
        self.models.retain(|m| m != model);
        self.models.len() != before
    }

    pub fn toggle_model(&mut self, model: &str) -> bool {
        if self.has_model(model) {
            self.remove_model(model);
            false
        } else {
            self.add_model(model)
        }
    }
}

/// Non-secret AI assistant configuration persisted in `appearance.conf`.
/// API keys are stored separately per channel ID in the OS Keyring via [`crate::secrets::SecretStore`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiPreferences {
    pub enabled: bool,
    /// Multi-channel provider configurations.
    pub channels: Vec<AiChannelConfig>,
    /// Channel ID bound to the primary chat & inline rewriting model.
    pub primary_channel_id: String,
    /// Primary model ID for chat & inline rewriting.
    pub primary_model: String,
    /// Optional channel ID bound to the fast continuation model (empty = same as primary).
    pub fast_channel_id: String,
    /// Optional lightweight model ID for fast inline continuation (empty = reuse primary).
    pub fast_model: String,
    /// Sampling temperature scaled by 100 (`0..=200`, e.g. `70` = 0.70).
    pub temperature_x100: u16,
    /// Optional custom writing style / system guidance appended to MarkVerse's editorial prompt.
    pub system_prompt: String,
    /// When true, bare `Enter` sends the AI chat message (`Shift+Enter` inserts newline);
    /// when false, `Ctrl+Enter` / `⌘+Enter` sends (`Enter` inserts newline).
    pub enter_to_send: bool,
    /// When true, persist AI chat sessions locally under `<app_data_dir>/ai_history/`.
    pub save_history: bool,
    /// When true, show native voice dictation controls in AI chat and Inline Magic Wand.
    pub speech_enabled: bool,
}

impl Default for AiPreferences {
    fn default() -> Self {
        let default_channel = AiChannelConfig::from_preset(
            AiProviderPresetId::DeepSeek.as_str(),
            AiProviderPresetId::DeepSeek.default_display_name(),
            AiProviderPresetId::DeepSeek,
        );
        let primary_channel_id = default_channel.id.clone();
        Self {
            enabled: false,
            channels: vec![default_channel],
            primary_channel_id,
            primary_model: String::new(),
            fast_channel_id: String::new(),
            fast_model: String::new(),
            temperature_x100: 70,
            system_prompt: String::new(),
            enter_to_send: true,
            save_history: true,
            speech_enabled: true,
        }
    }
}

impl AiPreferences {
    pub fn channel(&self, id: &str) -> Option<&AiChannelConfig> {
        self.channels.iter().find(|ch| ch.id == id)
    }

    pub fn channel_mut(&mut self, id: &str) -> Option<&mut AiChannelConfig> {
        self.channels.iter_mut().find(|ch| ch.id == id)
    }

    /// Generate a unique, valid ASCII channel ID derived from `base` (e.g. `"openai"`, `"openai-2"`).
    pub fn next_unique_channel_id(&self, base: &str) -> String {
        let slug: String = base
            .bytes()
            .filter(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            .map(|b| (b as char).to_ascii_lowercase())
            .take(36)
            .collect();
        let root = if slug.is_empty() {
            "channel".to_owned()
        } else {
            slug
        };
        if !self.channels.iter().any(|ch| ch.id == root) {
            return root;
        }
        for n in 2..=999 {
            let candidate = format!("{root}-{n}");
            if !self.channels.iter().any(|ch| ch.id == candidate) {
                return candidate;
            }
        }
        format!("{root}-extra")
    }

    /// Add a new channel from a curated preset, returning its newly allocated stable ID.
    pub fn add_channel_from_preset(
        &mut self,
        preset: AiProviderPresetId,
        localized_label: &str,
    ) -> Option<String> {
        if self.channels.len() >= MAX_AI_CHANNELS {
            return None;
        }
        let id = self.next_unique_channel_id(preset.as_str());
        let same_preset_count = self.channels.iter().filter(|c| c.preset == preset).count();
        let name = if same_preset_count == 0 {
            localized_label.to_owned()
        } else {
            format!("{localized_label} {}", same_preset_count + 1)
        };
        self.channels
            .push(AiChannelConfig::from_preset(id.clone(), name, preset));
        Some(id)
    }

    /// Resolve the active primary `(channel, model_id)` pair with graceful fallbacks.
    /// Returns `None` when no enabled channel has any configured/fetched model yet.
    pub fn resolved_primary(&self) -> Option<(&AiChannelConfig, String)> {
        if let Some(ch) = self.channel(&self.primary_channel_id).filter(|c| c.enabled) {
            let bound = self.primary_model.trim();
            if !bound.is_empty() {
                return Some((ch, bound.to_owned()));
            }
            if let Some(first) = ch.models.first() {
                return Some((ch, first.clone()));
            }
        }
        let ch = self
            .channels
            .iter()
            .find(|c| c.enabled && !c.models.is_empty())?;
        let first = ch.models.first()?;
        Some((ch, first.clone()))
    }

    /// Resolve the optional fast continuation `(channel, model_id)` pair (`None` = reuse primary).
    pub fn resolved_fast(&self) -> Option<(&AiChannelConfig, String)> {
        let fast_model = self.fast_model.trim();
        if fast_model.is_empty() {
            return None;
        }
        let target_id = if self.fast_channel_id.trim().is_empty() {
            self.primary_channel_id.as_str()
        } else {
            self.fast_channel_id.as_str()
        };
        let ch = self.channel(target_id).filter(|c| c.enabled)?;
        Some((ch, fast_model.to_owned()))
    }

    /// Resolve the effective `(channel, model_id)` pair for a request (`fast == true` uses the
    /// configured fast channel+model if present & enabled, otherwise falls back to primary).
    pub fn effective_target(&self, fast: bool) -> Option<(&AiChannelConfig, String)> {
        if fast && let Some(pair) = self.resolved_fast() {
            return Some(pair);
        }
        self.resolved_primary()
    }

    /// Ensure at least one channel exists and primary/fast bindings reference valid channels.
    pub fn ensure_valid_bindings(&mut self) {
        if self.channels.is_empty() {
            let def = AiChannelConfig::from_preset(
                AiProviderPresetId::DeepSeek.as_str(),
                AiProviderPresetId::DeepSeek.default_display_name(),
                AiProviderPresetId::DeepSeek,
            );
            self.primary_channel_id = def.id.clone();
            self.primary_model.clear();
            self.channels.push(def);
        }

        let primary_valid = self
            .channel(&self.primary_channel_id)
            .is_some_and(|c| c.enabled);
        if !primary_valid {
            if let Some(first_enabled) = self
                .channels
                .iter()
                .find(|c| c.enabled && !c.models.is_empty())
                .or_else(|| self.channels.iter().find(|c| c.enabled))
            {
                self.primary_channel_id = first_enabled.id.clone();
                self.primary_model = first_enabled.models.first().cloned().unwrap_or_default();
            } else if let Some(first) = self.channels.first() {
                self.primary_channel_id = first.id.clone();
                if self.primary_model.trim().is_empty() {
                    self.primary_model = first.models.first().cloned().unwrap_or_default();
                }
            }
        } else if self.primary_model.trim().is_empty()
            && let Some(ch) = self.channel(&self.primary_channel_id)
        {
            self.primary_model = ch.models.first().cloned().unwrap_or_default();
        }

        if !self.fast_model.trim().is_empty() {
            let target_id = if self.fast_channel_id.trim().is_empty() {
                self.primary_channel_id.as_str()
            } else {
                self.fast_channel_id.as_str()
            };
            if self.channel(target_id).is_none_or(|c| !c.enabled) {
                self.fast_channel_id.clear();
                self.fast_model.clear();
            }
        } else {
            self.fast_channel_id.clear();
        }
    }
}

/// Bounded resizable sidebar width in DIP (min / default / max).
pub const SIDEBAR_WIDTH_MIN: u16 = 200;
pub const SIDEBAR_WIDTH_DEFAULT: u16 = 264;
pub const SIDEBAR_WIDTH_MAX: u16 = 460;

/// Bounded resizable document outline (TOC) width in DIP (min / default / max).
pub const TOC_WIDTH_MIN: u16 = 160;
pub const TOC_WIDTH_DEFAULT: u16 = 216;
pub const TOC_WIDTH_MAX: u16 = 320;

/// Minimum persisted window dimensions in DIP (matches `WindowOptions::window_min_size`).
pub const WINDOW_MIN_WIDTH: u16 = 960;
pub const WINDOW_MIN_HEIGHT: u16 = 640;
const WINDOW_MAX_DIM: u16 = 16_384;
const WINDOW_COORD_LIMIT: i32 = 32_768;

/// Persisted window geometry in logical DIP.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowBoundsPref {
    pub x: i32,
    pub y: i32,
    pub width: u16,
    pub height: u16,
    pub maximized: bool,
}

impl WindowBoundsPref {
    /// Construct a validated window geometry, returning `None` for out-of-range
    /// or collapsed OS coordinates (such as Windows minimized `-32000,-32000`).
    pub fn new(x: i32, y: i32, width: u16, height: u16, maximized: bool) -> Option<Self> {
        if !(-WINDOW_COORD_LIMIT..=WINDOW_COORD_LIMIT).contains(&x)
            || !(-WINDOW_COORD_LIMIT..=WINDOW_COORD_LIMIT).contains(&y)
            || width < 400
            || height < 300
            || width > WINDOW_MAX_DIM
            || height > WINDOW_MAX_DIM
        {
            return None;
        }
        Some(Self {
            x,
            y,
            width: width.max(WINDOW_MIN_WIDTH),
            height: height.max(WINDOW_MIN_HEIGHT),
            maximized,
        })
    }

    pub fn parse(raw: &str) -> Option<Self> {
        let mut parts = raw.trim().split(',');
        let x: i32 = parts.next()?.trim().parse().ok()?;
        let y: i32 = parts.next()?.trim().parse().ok()?;
        let width: u16 = parts.next()?.trim().parse().ok()?;
        let height: u16 = parts.next()?.trim().parse().ok()?;
        let max_token = parts.next()?.trim();
        if parts.next().is_some() {
            return None;
        }
        let maximized = match max_token {
            "1" | "true" => true,
            "0" | "false" => false,
            _ => return None,
        };
        Self::new(x, y, width, height, maximized)
    }

    pub fn encode(self) -> String {
        format!(
            "{},{},{},{},{}",
            self.x,
            self.y,
            self.width,
            self.height,
            u8::from(self.maximized)
        )
    }
}

/// Read only the persisted `window_bounds` from the default preferences path
/// before the initial window is created so startup opens directly at the saved
/// geometry with zero jump. Never called in `--preview` / ephemeral mode.
pub fn load_saved_window_bounds() -> Option<WindowBoundsPref> {
    let path = path()?;
    let snapshot = storage::open_bounded(&path, 65_536).ok()?;
    Preferences::parse(&snapshot.source)
        .ok()
        .and_then(|p| p.window_bounds)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preferences {
    // ── Appearance ──────────────────────────────────────────────────────────
    pub theme: String,
    pub appearance: AppearanceMode,
    /// Retained for v1 compatibility (`appearance == AppearanceMode::System`).
    pub system: bool,
    pub language: UiLanguage,
    /// Interface chrome font size in DIP (`12` | `13` | `14`).
    pub ui_scale: u8,
    /// Optional explicit UI font family (`""` = platform default).
    pub ui_font: String,

    // ── Typography ──────────────────────────────────────────────────────────
    pub prose_font: ProseFont,
    /// Optional explicit prose/editor font family (`""` = follow `prose_font` preset).
    pub prose_font_family: String,
    /// Optional explicit code/monospace font family (`""` = platform modern monospace).
    pub code_font_family: String,
    /// Retained for backward compatibility with v1 callers (`prose_font == Serif`).
    pub serif: bool,
    /// Editor prose font size in DIP (`14..=24`).
    pub prose: u8,
    /// Line-height scaled by 100 (`150` = 1.50, `168` = 1.68, `185` = 1.85).
    pub line_height_x100: u16,
    /// Code block font size in DIP (`12..=18`).
    pub code_size: u8,
    /// Enable OpenType programming ligatures (`=>`, `!=`, `->`) in code blocks & source mode.
    pub code_ligatures: bool,
    /// Reading column width in DIP (`640` | `720` | `840` | `960`).
    pub column: u16,
    /// Whether Markdown tables auto-fit column widths by cell content (`true`) or use equal widths (`false`).
    pub table_auto_width: bool,
    /// Resizable file sidebar width in DIP (`SIDEBAR_WIDTH_MIN..=SIDEBAR_WIDTH_MAX`).
    pub sidebar_width: u16,
    /// Resizable docked outline (TOC) width in DIP (`TOC_WIDTH_MIN..=TOC_WIDTH_MAX`).
    pub toc_width: u16,
    /// Whether MarkVerse records and displays recently opened documents.
    pub show_recent_docs: bool,
    /// Experimental opt-in interactive knowledge graph view (default `false`).
    pub experimental_graph_view: bool,
    /// Opt-in Windows Explorer / Desktop Spacebar Quick Look preview (default `false`).
    pub windows_quicklook: bool,

    // ── Reading & Preview ───────────────────────────────────────────────────
    pub open_in_preview: bool,
    pub reading_ribbon: bool,
    pub toc_auto_open: bool,
    pub toc_in_sidebar: bool,
    pub hide_md_ext: bool,
    pub prune_empty_dirs: bool,
    pub show_hidden_dirs: bool,

    // ── Writing ─────────────────────────────────────────────────────────────
    pub auto_quiet_chrome: bool,
    pub paragraph_focus: bool,
    pub focus_mode: bool,
    pub typewriter: bool,
    pub auto_pairs: bool,
    /// Code-block Tab indentation width (`2` | `4`).
    pub tab_size: u8,

    // ── General / Window & Lifecycle ────────────────────────────────────────
    pub startup_behavior: StartupBehavior,
    pub close_behavior: CloseBehavior,
    /// Enable OS-level global shortcut to summon/hide MarkVerse from anywhere.
    pub global_hotkey_enabled: bool,
    /// Canonical GPUI-style shortcut string for global summon/hide (e.g. `"ctrl-alt-m"`).
    pub global_hotkey: String,
    /// Automatically save named, non-conflicting dirty documents when the window loses focus.
    pub autosave_on_blur: bool,
    pub external_change_policy: ExternalChangePolicy,
    /// Show Chrome-style multi-tab bar (`true`) or quiet single-document mode (`false`).
    pub multi_tab: bool,

    // ── Files ───────────────────────────────────────────────────────────────
    pub line_ending: LineEndingPref,
    /// Automatically save named, non-conflicting dirty documents after typing idle.
    pub autosave: bool,

    // ── Media & Image Storage ───────────────────────────────────────────────
    pub media: MediaPreferences,

    // ── AI Writing Assistant ────────────────────────────────────────────────
    pub ai: AiPreferences,

    // ── Software Updates ────────────────────────────────────────────────────
    pub update_auto_check: bool,
    pub update_source: crate::updater::UpdateSource,
    pub update_include_prerelease: bool,

    // ── Custom Keyboard Shortcuts (action_id -> GPUI keystroke string) ──────
    pub shortcuts: BTreeMap<String, String>,

    // ── Persisted Window Geometry (silent desktop state, no settings UI) ────
    pub window_bounds: Option<WindowBoundsPref>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            theme: "paper".into(),
            appearance: AppearanceMode::System,
            system: true,
            language: UiLanguage::ZhCn,
            ui_scale: crate::typography::UI_SCALE_DEFAULT,
            ui_font: String::new(),
            prose_font: ProseFont::System,
            prose_font_family: String::new(),
            code_font_family: String::new(),
            serif: false,
            prose: crate::typography::PROSE_SIZE_DEFAULT,
            line_height_x100: crate::typography::LINE_HEIGHT_DEFAULT_X100,
            code_size: crate::typography::CODE_SIZE_DEFAULT,
            code_ligatures: true,
            column: 720,
            table_auto_width: true,
            sidebar_width: SIDEBAR_WIDTH_DEFAULT,
            toc_width: TOC_WIDTH_DEFAULT,
            show_recent_docs: true,
            experimental_graph_view: false,
            windows_quicklook: false,
            open_in_preview: false,
            reading_ribbon: true,
            toc_auto_open: true,
            toc_in_sidebar: false,
            hide_md_ext: true,
            prune_empty_dirs: true,
            show_hidden_dirs: false,
            auto_quiet_chrome: true,
            paragraph_focus: false,
            focus_mode: false,
            typewriter: false,
            auto_pairs: true,
            tab_size: 2,
            startup_behavior: StartupBehavior::RestoreSession,
            close_behavior: CloseBehavior::Quit,
            global_hotkey_enabled: false,
            global_hotkey: DEFAULT_GLOBAL_HOTKEY.into(),
            autosave_on_blur: false,
            external_change_policy: ExternalChangePolicy::Prompt,
            multi_tab: true,
            line_ending: LineEndingPref::Auto,
            autosave: false,
            media: MediaPreferences::default(),
            ai: AiPreferences::default(),
            update_auto_check: true,
            update_source: crate::updater::UpdateSource::GitHub,
            update_include_prerelease: true,
            shortcuts: BTreeMap::new(),
            window_bounds: None,
        }
    }
}

/// Canonical 8 editorial theme families, each with paired Light & Dark editions.
pub const THEMES: [&str; 8] = [
    "paper", "warm", "mist", "sage", "graphite", "sakura", "lavender", "amber",
];

fn normalize_legacy_theme(raw: &str) -> Option<(&'static str, bool)> {
    match raw {
        "paper" | "pearl" => Some(("paper", false)),
        "warm" => Some(("warm", false)),
        "mist" => Some(("mist", false)),
        "sage" => Some(("sage", false)),
        "graphite" => Some(("graphite", true)),
        "sakura" => Some(("sakura", false)),
        "lavender" => Some(("lavender", false)),
        "amber" | "sand" => Some(("amber", false)),
        "ink" => Some(("mist", true)),
        "pine" => Some(("sage", true)),
        "plum" => Some(("lavender", true)),
        _ => None,
    }
}

impl Preferences {
    pub fn parse(text: &str) -> io::Result<Self> {
        if text.len() > 65_536 {
            return Err(io::Error::other("外观配置过大，保留原文件"));
        }
        let mut lines = text.lines();
        let header = lines.next();
        if !matches!(
            header,
            Some("markgo-appearance-v1" | "markgo-appearance-v2" | "markverse-appearance-v2")
        ) {
            return Err(io::Error::other("外观配置版本不受支持，保留原文件"));
        }
        let mut result = Self::default();
        let mut explicit_font = false;
        let mut explicit_appearance = false;
        let mut legacy_dark_theme = false;
        let mut has_ai_channels = false;
        let mut legacy_ai_preset: Option<AiProviderPresetId> = None;
        let mut legacy_ai_base_url = String::new();
        let mut legacy_ai_model = String::new();
        let mut legacy_ai_fast_model = String::new();
        for line in lines {
            if line.trim().is_empty() {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                return Err(io::Error::other("外观配置格式不正确"));
            };
            match key {
                "theme" => {
                    if let Some((canonical, was_dark_only)) = normalize_legacy_theme(value) {
                        result.theme = canonical.into();
                        legacy_dark_theme = was_dark_only;
                    } else if valid_custom_theme_id(value) {
                        result.theme = value.to_owned();
                        legacy_dark_theme = false;
                    } else {
                        return Err(io::Error::other("未知主题配置，保留原文件"));
                    }
                }
                "appearance" => {
                    result.appearance = AppearanceMode::parse(value)
                        .ok_or_else(|| io::Error::other("未知外观模式配置"))?;
                    result.system = result.appearance == AppearanceMode::System;
                    explicit_appearance = true;
                }
                "serif" => {
                    result.serif = value.parse().map_err(io::Error::other)?;
                    if !explicit_font {
                        result.prose_font = if result.serif {
                            ProseFont::Serif
                        } else {
                            ProseFont::System
                        };
                    }
                }
                "prose_font" => {
                    let font = ProseFont::parse(value)
                        .ok_or_else(|| io::Error::other("未知正文字体配置"))?;
                    result.prose_font = font;
                    result.serif = font == ProseFont::Serif;
                    explicit_font = true;
                }
                "system" => {
                    result.system = value.parse().map_err(io::Error::other)?;
                    if !explicit_appearance && result.system {
                        result.appearance = AppearanceMode::System;
                    }
                }
                "language" => {
                    result.language = UiLanguage::parse(value)
                        .ok_or_else(|| io::Error::other("未知界面语言配置"))?;
                }
                "ui_scale" => {
                    result.ui_scale = value.parse().map_err(io::Error::other)?;
                    if !(crate::typography::UI_SCALE_MIN..=crate::typography::UI_SCALE_MAX)
                        .contains(&result.ui_scale)
                    {
                        return Err(io::Error::other("界面字号超出范围"));
                    }
                }
                "ui_font" => {
                    if !valid_font_name(value) {
                        return Err(io::Error::other("界面字体名称无效"));
                    }
                    result.ui_font = value.to_owned();
                }
                "prose_font_family" => {
                    if !valid_font_name(value) {
                        return Err(io::Error::other("正文字体名称无效"));
                    }
                    result.prose_font_family = value.to_owned();
                }
                "code_font_family" => {
                    if !valid_font_name(value) {
                        return Err(io::Error::other("代码字体名称无效"));
                    }
                    result.code_font_family = value.to_owned();
                }
                "prose" => {
                    result.prose = value.parse().map_err(io::Error::other)?;
                    if !(14..=24).contains(&result.prose) {
                        return Err(io::Error::other("字号超出范围"));
                    }
                }
                "line_height" => {
                    result.line_height_x100 = value.parse().map_err(io::Error::other)?;
                    if ![150, 168, 185].contains(&result.line_height_x100) {
                        return Err(io::Error::other("行高超出范围"));
                    }
                }
                "code_size" => {
                    result.code_size = value.parse().map_err(io::Error::other)?;
                    if !(12..=18).contains(&result.code_size) {
                        return Err(io::Error::other("代码字号超出范围"));
                    }
                }
                "code_ligatures" => {
                    result.code_ligatures = value.parse().map_err(io::Error::other)?;
                }
                "column" => {
                    result.column = value.parse().map_err(io::Error::other)?;
                    if ![640, 720, 840, 960].contains(&result.column) {
                        return Err(io::Error::other("阅读宽度超出范围"));
                    }
                }
                "table_auto_width" => {
                    result.table_auto_width = value.parse().map_err(io::Error::other)?;
                }
                "sidebar_width" => {
                    result.sidebar_width = value.parse().map_err(io::Error::other)?;
                    if !(SIDEBAR_WIDTH_MIN..=SIDEBAR_WIDTH_MAX).contains(&result.sidebar_width) {
                        return Err(io::Error::other("侧边栏宽度超出范围"));
                    }
                }
                "toc_width" => {
                    let parsed: u16 = value.parse().map_err(io::Error::other)?;
                    result.toc_width = parsed.clamp(TOC_WIDTH_MIN, TOC_WIDTH_MAX);
                }
                "show_recent_docs" => {
                    result.show_recent_docs = value.parse().map_err(io::Error::other)?;
                }
                "experimental_graph_view" => {
                    result.experimental_graph_view = value.parse().map_err(io::Error::other)?;
                }
                "windows_quicklook" => {
                    result.windows_quicklook = value.parse().map_err(io::Error::other)?;
                }
                "open_in_preview" => {
                    result.open_in_preview = value.parse().map_err(io::Error::other)?
                }
                "reading_ribbon" => {
                    result.reading_ribbon = value.parse().map_err(io::Error::other)?
                }
                "toc_auto_open" => {
                    result.toc_auto_open = value.parse().map_err(io::Error::other)?
                }
                "toc_in_sidebar" => {
                    result.toc_in_sidebar = value.parse().map_err(io::Error::other)?
                }
                "hide_md_ext" => result.hide_md_ext = value.parse().map_err(io::Error::other)?,
                "prune_empty_dirs" => {
                    result.prune_empty_dirs = value.parse().map_err(io::Error::other)?
                }
                "show_hidden_dirs" => {
                    result.show_hidden_dirs = value.parse().map_err(io::Error::other)?
                }
                "auto_quiet_chrome" => {
                    result.auto_quiet_chrome = value.parse().map_err(io::Error::other)?
                }
                "paragraph_focus" => {
                    result.paragraph_focus = value.parse().map_err(io::Error::other)?
                }
                "focus_mode" => result.focus_mode = value.parse().map_err(io::Error::other)?,
                "typewriter" => result.typewriter = value.parse().map_err(io::Error::other)?,
                "auto_pairs" => result.auto_pairs = value.parse().map_err(io::Error::other)?,
                "tab_size" => {
                    result.tab_size = value.parse().map_err(io::Error::other)?;
                    if ![2, 4].contains(&result.tab_size) {
                        return Err(io::Error::other("缩进宽度超出范围"));
                    }
                }
                "line_ending" => {
                    result.line_ending = LineEndingPref::parse(value)
                        .ok_or_else(|| io::Error::other("未知换行符配置"))?;
                }
                "autosave" => {
                    result.autosave = value.parse().map_err(io::Error::other)?;
                }
                "media_storage" => {
                    result.media.storage = ImageStorageMode::parse(value)
                        .ok_or_else(|| io::Error::other("未知图片存储方式"))?;
                }
                "media_local_layout" => {
                    result.media.local_layout = LocalImageLayout::parse(value)
                        .ok_or_else(|| io::Error::other("未知本地图片目录策略"))?;
                }
                "media_local_custom_dir" => {
                    if !valid_setting_str(value) {
                        return Err(io::Error::other("自定义图片目录无效"));
                    }
                    result.media.local_custom_dir = value.to_owned();
                }
                "media_naming" => {
                    result.media.naming = ImageNamingRule::parse(value)
                        .ok_or_else(|| io::Error::other("未知图片命名规则"))?;
                }
                "media_load_remote" => {
                    result.media.load_remote_images = value.parse().map_err(io::Error::other)?;
                }
                "media_s3_preset" => {
                    result.media.s3.preset = S3PresetId::parse(value)
                        .ok_or_else(|| io::Error::other("未知 S3 平台预设"))?;
                }
                "media_s3_endpoint" => {
                    if !valid_setting_str(value) {
                        return Err(io::Error::other("S3 Endpoint 配置无效"));
                    }
                    result.media.s3.endpoint = value.to_owned();
                }
                "media_s3_region" => {
                    if !valid_font_name(value) {
                        return Err(io::Error::other("S3 Region 配置无效"));
                    }
                    result.media.s3.region = value.to_owned();
                }
                "media_s3_bucket" => {
                    if !valid_setting_str(value) {
                        return Err(io::Error::other("S3 Bucket 配置无效"));
                    }
                    result.media.s3.bucket = value.to_owned();
                }
                "media_s3_prefix" => {
                    if !valid_setting_str(value) {
                        return Err(io::Error::other("S3 路径前缀配置无效"));
                    }
                    result.media.s3.path_prefix = value.to_owned();
                }
                "media_s3_public_domain" => {
                    if !valid_setting_str(value) {
                        return Err(io::Error::other("S3 公开域名配置无效"));
                    }
                    result.media.s3.public_domain = value.to_owned();
                }
                "media_s3_access_key_id" => {
                    if !valid_setting_str(value) {
                        return Err(io::Error::other("S3 Access Key ID 无效"));
                    }
                    result.media.s3.access_key_id = value.to_owned();
                }
                "media_picgo_url" => {
                    if !valid_setting_str(value) {
                        return Err(io::Error::other("PicGo 上传地址配置无效"));
                    }
                    result.media.picgo_server_url = if value.trim().is_empty() {
                        DEFAULT_PICGO_SERVER_URL.to_owned()
                    } else {
                        value.to_owned()
                    };
                }
                "media_s3_path_style" => {
                    result.media.s3.force_path_style = value.parse().map_err(io::Error::other)?;
                }
                "media_s3_fallback_local" => {
                    result.media.s3.fallback_to_local = value.parse().map_err(io::Error::other)?;
                }
                "ai_enabled" => {
                    result.ai.enabled = value.parse().map_err(io::Error::other)?;
                }
                "ai_channels" => {
                    result.ai.channels = decode_ai_channels(value)
                        .ok_or_else(|| io::Error::other("AI 多渠道配置无效"))?;
                    has_ai_channels = true;
                }
                "ai_primary_channel" => {
                    if !value.is_empty() && !valid_channel_id(value) {
                        return Err(io::Error::other("AI 主渠道标识无效"));
                    }
                    result.ai.primary_channel_id = value.to_owned();
                }
                "ai_fast_channel" => {
                    if !value.is_empty() && !valid_channel_id(value) {
                        return Err(io::Error::other("AI 续写渠道标识无效"));
                    }
                    result.ai.fast_channel_id = value.to_owned();
                }
                "ai_preset" => {
                    legacy_ai_preset = Some(
                        AiProviderPresetId::parse(value)
                            .ok_or_else(|| io::Error::other("未知 AI 服务商预设"))?,
                    );
                }
                "ai_base_url" => {
                    if !valid_setting_str(value) {
                        return Err(io::Error::other("AI 接口地址配置无效"));
                    }
                    legacy_ai_base_url = value.to_owned();
                }
                "ai_model" => {
                    if !valid_setting_str(value) {
                        return Err(io::Error::other("AI 主模型配置无效"));
                    }
                    result.ai.primary_model = value.to_owned();
                    legacy_ai_model = value.to_owned();
                }
                "ai_fast_model" => {
                    if !valid_setting_str(value) {
                        return Err(io::Error::other("AI 续写模型配置无效"));
                    }
                    result.ai.fast_model = value.to_owned();
                    legacy_ai_fast_model = value.to_owned();
                }
                "ai_temperature" => {
                    result.ai.temperature_x100 = value.parse().map_err(io::Error::other)?;
                    if result.ai.temperature_x100 > 200 {
                        return Err(io::Error::other("AI 温度参数超出范围"));
                    }
                }
                "ai_system_prompt" => {
                    result.ai.system_prompt = decode_multiline_setting(value)
                        .ok_or_else(|| io::Error::other("AI 风格提示词无效"))?;
                }
                "ai_enter_to_send" => {
                    result.ai.enter_to_send = value.parse().map_err(io::Error::other)?;
                }
                "ai_save_history" => {
                    result.ai.save_history = value.parse().map_err(io::Error::other)?;
                }
                "ai_speech_enabled" => {
                    result.ai.speech_enabled = value.parse().map_err(io::Error::other)?;
                }
                "startup_behavior" => {
                    result.startup_behavior = StartupBehavior::parse(value)
                        .ok_or_else(|| io::Error::other("未知启动行为配置"))?;
                }
                "close_behavior" => {
                    result.close_behavior = CloseBehavior::parse(value)
                        .ok_or_else(|| io::Error::other("未知关闭窗口行为配置"))?;
                }
                "global_hotkey_enabled" => {
                    result.global_hotkey_enabled = value.parse().map_err(io::Error::other)?;
                }
                "global_hotkey" => {
                    if valid_shortcut_binding(value) {
                        result.global_hotkey = value.to_owned();
                    }
                }
                "autosave_on_blur" => {
                    result.autosave_on_blur = value.parse().map_err(io::Error::other)?;
                }
                "external_change_policy" => {
                    result.external_change_policy = ExternalChangePolicy::parse(value)
                        .ok_or_else(|| io::Error::other("未知外部变更处理策略"))?;
                }
                "multi_tab" => {
                    result.multi_tab = value.parse().map_err(io::Error::other)?;
                }
                "update_auto_check" => {
                    result.update_auto_check = value.parse().map_err(io::Error::other)?;
                }
                "update_source" => {
                    result.update_source = crate::updater::UpdateSource::parse(value)
                        .ok_or_else(|| io::Error::other("未知软件更新源"))?;
                }
                "update_include_prerelease" => {
                    result.update_include_prerelease = value.parse().map_err(io::Error::other)?;
                }
                k if k.starts_with("shortcut.") => {
                    let id = &k["shortcut.".len()..];
                    if default_shortcut_binding(id).is_some() && valid_shortcut_binding(value) {
                        result.shortcuts.insert(id.to_owned(), value.to_owned());
                    }
                }
                "window_bounds" => {
                    result.window_bounds = WindowBoundsPref::parse(value);
                }
                _ => {
                    log::warn!("ignoring unknown preference key: {key}");
                }
            }
        }
        if !explicit_appearance && !result.system && legacy_dark_theme {
            result.appearance = AppearanceMode::Dark;
        }
        if !has_ai_channels {
            // Migrate legacy single-provider settings into one channel preserving its Keyring ID (`ai.<preset>.api_key`).
            let preset = legacy_ai_preset.unwrap_or(AiProviderPresetId::DeepSeek);
            let mut models = Vec::new();
            let primary_model = if !legacy_ai_model.trim().is_empty() {
                legacy_ai_model.trim().to_owned()
            } else {
                preset.default_model().to_owned()
            };
            if !primary_model.is_empty() {
                models.push(primary_model.clone());
            }
            let fast_model = legacy_ai_fast_model.trim().to_owned();
            if !fast_model.is_empty() && !models.iter().any(|m| m == &fast_model) {
                models.push(fast_model.clone());
            }
            let ch = AiChannelConfig {
                id: preset.as_str().to_owned(),
                name: preset.default_display_name().to_owned(),
                preset,
                protocol: preset.default_protocol(),
                base_url: legacy_ai_base_url,
                enabled: true,
                models,
            };
            result.ai.primary_channel_id = ch.id.clone();
            result.ai.primary_model = primary_model;
            if !fast_model.is_empty() {
                result.ai.fast_channel_id = ch.id.clone();
                result.ai.fast_model = fast_model;
            } else {
                result.ai.fast_channel_id.clear();
                result.ai.fast_model.clear();
            }
            result.ai.channels = vec![ch];
        }
        result.ai.ensure_valid_bindings();
        Ok(result)
    }

    pub fn encode(&self) -> Arc<str> {
        let prose_font = if self.serif && self.prose_font == ProseFont::System {
            ProseFont::Serif
        } else {
            self.prose_font
        };
        let serif = prose_font == ProseFont::Serif;
        let system = self.appearance == AppearanceMode::System;
        let mut out = format!(
            "markverse-appearance-v2\n\
theme={}\n\
appearance={}\n\
system={}\n\
language={}\n\
ui_scale={}\n\
ui_font={}\n\
prose_font={}\n\
prose_font_family={}\n\
code_font_family={}\n\
serif={}\n\
prose={}\n\
line_height={}\n\
code_size={}\n\
code_ligatures={}\n\
column={}\n\
table_auto_width={}\n\
sidebar_width={}\n\
toc_width={}\n\
show_recent_docs={}\n\
experimental_graph_view={}\n\
windows_quicklook={}\n\
open_in_preview={}\n\
reading_ribbon={}\n\
toc_auto_open={}\n\
toc_in_sidebar={}\n\
hide_md_ext={}\n\
prune_empty_dirs={}\n\
show_hidden_dirs={}\n\
auto_quiet_chrome={}\n\
paragraph_focus={}\n\
focus_mode={}\n\
typewriter={}\n\
auto_pairs={}\n\
tab_size={}\n\
line_ending={}\n\
autosave={}\n\
media_storage={}\n\
media_local_layout={}\n\
media_local_custom_dir={}\n\
media_naming={}\n\
media_load_remote={}\n\
media_s3_preset={}\n\
media_s3_endpoint={}\n\
media_s3_region={}\n\
media_s3_bucket={}\n\
media_s3_prefix={}\n\
media_s3_public_domain={}\n\
media_s3_access_key_id={}\n\
media_s3_path_style={}\n\
media_s3_fallback_local={}\n\
media_picgo_url={}\n\
ai_enabled={}\n\
ai_channels={}\n\
ai_primary_channel={}\n\
ai_model={}\n\
ai_fast_channel={}\n\
ai_fast_model={}\n\
ai_temperature={}\n\
ai_system_prompt={}\n\
ai_enter_to_send={}\n\
ai_save_history={}\n\
ai_speech_enabled={}\n\
update_source={}\n\
update_include_prerelease={}\n\
startup_behavior={}\n\
close_behavior={}\n\
global_hotkey_enabled={}\n\
global_hotkey={}\n\
autosave_on_blur={}\n\
external_change_policy={}\n\
multi_tab={}\n\
update_auto_check={}\n",
            self.theme,
            self.appearance.as_str(),
            system,
            self.language.as_str(),
            self.ui_scale,
            sanitize_font_name(&self.ui_font),
            prose_font.as_str(),
            sanitize_font_name(&self.prose_font_family),
            sanitize_font_name(&self.code_font_family),
            serif,
            self.prose,
            self.line_height_x100,
            self.code_size,
            self.code_ligatures,
            self.column,
            self.table_auto_width,
            self.sidebar_width
                .clamp(SIDEBAR_WIDTH_MIN, SIDEBAR_WIDTH_MAX),
            self.toc_width.clamp(TOC_WIDTH_MIN, TOC_WIDTH_MAX),
            self.show_recent_docs,
            self.experimental_graph_view,
            self.windows_quicklook,
            self.open_in_preview,
            self.reading_ribbon,
            self.toc_auto_open,
            self.toc_in_sidebar,
            self.hide_md_ext,
            self.prune_empty_dirs,
            self.show_hidden_dirs,
            self.auto_quiet_chrome,
            self.paragraph_focus,
            self.focus_mode,
            self.typewriter,
            self.auto_pairs,
            self.tab_size,
            self.line_ending.as_str(),
            self.autosave,
            self.media.storage.as_str(),
            self.media.local_layout.as_str(),
            sanitize_setting_str(&self.media.local_custom_dir),
            self.media.naming.as_str(),
            self.media.load_remote_images,
            self.media.s3.preset.as_str(),
            sanitize_setting_str(&self.media.s3.endpoint),
            sanitize_font_name(&self.media.s3.region),
            sanitize_setting_str(&self.media.s3.bucket),
            sanitize_setting_str(&self.media.s3.path_prefix),
            sanitize_setting_str(&self.media.s3.public_domain),
            sanitize_setting_str(&self.media.s3.access_key_id),
            self.media.s3.force_path_style,
            self.media.s3.fallback_to_local,
            sanitize_setting_str(&self.media.picgo_server_url),
            self.ai.enabled,
            encode_ai_channels(&self.ai.channels),
            sanitize_channel_id(&self.ai.primary_channel_id),
            sanitize_setting_str(&self.ai.primary_model),
            sanitize_channel_id(&self.ai.fast_channel_id),
            sanitize_setting_str(&self.ai.fast_model),
            self.ai.temperature_x100.min(200),
            encode_multiline_setting(&self.ai.system_prompt),
            self.ai.enter_to_send,
            self.ai.save_history,
            self.ai.speech_enabled,
            self.update_source.as_str(),
            self.update_include_prerelease,
            self.startup_behavior.as_str(),
            self.close_behavior.as_str(),
            self.global_hotkey_enabled,
            if valid_shortcut_binding(&self.global_hotkey) {
                self.global_hotkey.as_str()
            } else {
                DEFAULT_GLOBAL_HOTKEY
            },
            self.autosave_on_blur,
            self.external_change_policy.as_str(),
            self.multi_tab,
            self.update_auto_check,
        );
        if let Some(wb) = self.window_bounds {
            out.push_str("window_bounds=");
            out.push_str(&wb.encode());
            out.push('\n');
        }
        for (id, binding) in &self.shortcuts {
            if default_shortcut_binding(id).is_some() && valid_shortcut_binding(binding) {
                out.push_str("shortcut.");
                out.push_str(id);
                out.push('=');
                out.push_str(binding);
                out.push('\n');
            }
        }
        Arc::from(out)
    }
}

fn valid_custom_theme_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
}

fn valid_channel_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 48
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
}

fn sanitize_channel_id(value: &str) -> String {
    value
        .bytes()
        .filter(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        .map(|b| (b as char).to_ascii_lowercase())
        .take(48)
        .collect()
}

#[derive(serde::Serialize, serde::Deserialize)]
struct PersistedAiChannel {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    preset: String,
    #[serde(default)]
    protocol: String,
    #[serde(default)]
    base_url: String,
    #[serde(default = "default_true")]
    enabled: bool,
    #[serde(default)]
    models: Vec<String>,
}

fn default_true() -> bool {
    true
}

fn encode_ai_channels(channels: &[AiChannelConfig]) -> String {
    let payload: Vec<PersistedAiChannel> = channels
        .iter()
        .take(MAX_AI_CHANNELS)
        .map(|ch| PersistedAiChannel {
            id: sanitize_channel_id(&ch.id),
            name: sanitize_setting_str(&ch.name),
            preset: ch.preset.as_str().to_owned(),
            protocol: ch.protocol.as_str().to_owned(),
            base_url: sanitize_setting_str(&ch.base_url),
            enabled: ch.enabled,
            models: ch
                .models
                .iter()
                .take(MAX_AI_MODELS_PER_CHANNEL)
                .map(|m| sanitize_setting_str(m))
                .filter(|m| !m.is_empty())
                .collect(),
        })
        .collect();
    serde_json::to_string(&payload).unwrap_or_else(|_| "[]".into())
}

fn decode_ai_channels(value: &str) -> Option<Vec<AiChannelConfig>> {
    if value.len() > 32_768 || value.chars().any(|c| c.is_control()) {
        return None;
    }
    let raw: Vec<PersistedAiChannel> = serde_json::from_str(value).ok()?;
    let mut channels = Vec::with_capacity(raw.len().min(MAX_AI_CHANNELS));
    for item in raw.into_iter().take(MAX_AI_CHANNELS) {
        let id = sanitize_channel_id(&item.id);
        if id.is_empty() || channels.iter().any(|c: &AiChannelConfig| c.id == id) {
            continue;
        }
        let preset = AiProviderPresetId::parse(&item.preset).unwrap_or(AiProviderPresetId::Custom);
        // Built-in providers own a fixed wire protocol; only `Custom` allows protocol selection.
        let protocol = if preset == AiProviderPresetId::Custom {
            AiProtocol::parse(&item.protocol).unwrap_or_else(|| preset.default_protocol())
        } else {
            preset.default_protocol()
        };
        let name = sanitize_setting_str(&item.name);
        let base_url = sanitize_setting_str(&item.base_url);
        let mut models = Vec::new();
        for m in item.models.into_iter().take(MAX_AI_MODELS_PER_CHANNEL) {
            let clean = sanitize_setting_str(&m);
            if !clean.is_empty() && !models.iter().any(|x| x == &clean) {
                models.push(clean);
            }
        }
        if preset.is_local_cli() && models.is_empty() {
            models.push(LOCAL_CLI_DEFAULT_MODEL.to_owned());
        }
        channels.push(AiChannelConfig {
            id,
            name: if name.is_empty() {
                preset.default_display_name().to_owned()
            } else {
                name
            },
            preset,
            protocol,
            base_url,
            enabled: item.enabled,
            models,
        });
    }
    Some(channels)
}

fn valid_font_name(value: &str) -> bool {
    value.chars().count() <= 96 && value.len() <= 384 && !value.chars().any(|c| c.is_control())
}

fn sanitize_font_name(value: &str) -> String {
    let cleaned: String = value.chars().filter(|c| !c.is_control()).take(96).collect();
    cleaned.trim().to_owned()
}

fn valid_setting_str(value: &str) -> bool {
    value.chars().count() <= 512 && value.len() <= 2048 && !value.chars().any(|c| c.is_control())
}

fn sanitize_setting_str(value: &str) -> String {
    let cleaned: String = value
        .chars()
        .filter(|c| !c.is_control())
        .take(512)
        .collect();
    cleaned.trim().to_owned()
}

/// Encode a bounded multi-line text setting (`\n` -> `\\n`, `\` -> `\\`) for single-line config storage.
fn encode_multiline_setting(value: &str) -> String {
    let mut out = String::with_capacity(value.len().min(4096));
    let mut count = 0usize;
    for ch in value.trim().chars() {
        if count >= 2048 {
            break;
        }
        match ch {
            '\r' => continue,
            '\n' => out.push_str("\\n"),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => continue,
            c => out.push(c),
        }
        count += 1;
    }
    out
}

/// Decode a multi-line text setting previously written by [`encode_multiline_setting`].
fn decode_multiline_setting(value: &str) -> Option<String> {
    if value.len() > 16_384 || value.chars().any(|c| c.is_control()) {
        return None;
    }
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    Some(out)
}

pub struct Store {
    path: PathBuf,
    snapshot: Option<FileSnapshot>,
}
impl Store {
    pub fn load_with_fallback(
        path: PathBuf,
        previous: Option<PathBuf>,
    ) -> io::Result<(Self, Preferences)> {
        let (store, preferences) = Self::load(path)?;
        if store.snapshot.is_none()
            && let Some(previous) = previous
        {
            if let Ok(snapshot) = storage::open_bounded(&previous, 64 * 1024)
                && let Ok(parsed) = Preferences::parse(&snapshot.source)
            {
                return Ok((store, parsed));
            }
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Appearance {
                theme: String,
                #[serde(rename = "fontSize")]
                prose: f32,
                width: f32,
                serif: bool,
            }
            let snapshot = match storage::open_bounded(&previous, 64 * 1024) {
                Ok(s) => s,
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((store, preferences)),
                Err(e) => return Err(e),
            };
            let old: Appearance =
                serde_json::from_str(&snapshot.source).map_err(io::Error::other)?;
            if !(normalize_legacy_theme(old.theme.as_str()).is_some() || old.theme == "system")
                || !(14. ..=24.).contains(&old.prose)
                || ![640., 720., 840.].contains(&old.width)
            {
                return Err(io::Error::other("旧外观配置无效，已保留原文件"));
            }
            let (theme, appearance) = if old.theme == "system" {
                ("paper".into(), AppearanceMode::System)
            } else {
                let (canonical, dark) =
                    normalize_legacy_theme(&old.theme).unwrap_or(("paper", false));
                (
                    canonical.into(),
                    if dark {
                        AppearanceMode::Dark
                    } else {
                        AppearanceMode::Light
                    },
                )
            };
            return Ok((
                store,
                Preferences {
                    system: appearance == AppearanceMode::System,
                    appearance,
                    theme,
                    prose: old.prose.round() as u8,
                    column: old.width as u16,
                    serif: old.serif,
                    prose_font: if old.serif {
                        ProseFont::Serif
                    } else {
                        ProseFont::System
                    },
                    ..Preferences::default()
                },
            ));
        }
        Ok((store, preferences))
    }
    pub fn load(path: PathBuf) -> io::Result<(Self, Preferences)> {
        match storage::open(&path) {
            Ok(snapshot) => {
                let preferences = Preferences::parse(&snapshot.source)?;
                Ok((
                    Self {
                        path,
                        snapshot: Some(snapshot),
                    },
                    preferences,
                ))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok((
                Self {
                    path,
                    snapshot: None,
                },
                Preferences::default(),
            )),
            Err(error) => Err(error),
        }
    }
    pub fn write_in_place(&mut self, preferences: Preferences) -> io::Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let source = preferences.encode();
        self.snapshot = Some(if let Some(snapshot) = &self.snapshot {
            storage::save(snapshot, source)?
        } else {
            storage::create(&self.path, source)?
        });
        Ok(())
    }
    pub fn write(mut self, preferences: Preferences) -> io::Result<Self> {
        self.write_in_place(preferences)?;
        Ok(self)
    }
}
fn config_base() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME")
        .map(PathBuf::from)
        .map(|p| p.join("Library/Application Support"));
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("APPDATA").map(PathBuf::from);
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|p| p.join(".config"))
        });
    base
}

pub fn path() -> Option<PathBuf> {
    config_base().map(|p| p.join("MarkVerse").join("native").join("appearance.conf"))
}

/// Directory for user-supplied custom theme palettes (`*.toml`).
pub fn themes_dir() -> Option<PathBuf> {
    config_base().map(|p| p.join("MarkVerse").join("themes"))
}

/// Legacy MarkGo settings path checked read-only when upgrading to MarkVerse.
pub fn legacy_path() -> Option<PathBuf> {
    config_base().map(|p| p.join("MarkGo").join("native").join("appearance.conf"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v1_and_v2_preferences_round_trip() {
        let v1 =
            "markgo-appearance-v1\ntheme=sakura\nprose=17\ncolumn=840\nserif=true\nsystem=false\n";
        let parsed = Preferences::parse(v1).unwrap();
        assert_eq!(parsed.theme, "sakura");
        assert_eq!(parsed.prose, 17);
        assert_eq!(parsed.column, 840);
        assert!(parsed.serif);
        assert_eq!(parsed.prose_font, ProseFont::Serif);

        let full = Preferences {
            theme: "sage".into(),
            appearance: AppearanceMode::Dark,
            language: UiLanguage::En,
            ui_scale: 14,
            ui_font: "Segoe UI".into(),
            prose_font: ProseFont::Mono,
            prose_font_family: "Source Han Serif SC".into(),
            code_font_family: "JetBrains Mono".into(),
            serif: false,
            prose: 16,
            line_height_x100: 185,
            code_size: 14,
            code_ligatures: false,
            column: 960,
            table_auto_width: false,
            sidebar_width: 320,
            toc_width: 260,
            show_recent_docs: false,
            experimental_graph_view: true,
            windows_quicklook: true,
            open_in_preview: false,
            reading_ribbon: false,
            toc_auto_open: false,
            toc_in_sidebar: true,
            hide_md_ext: false,
            prune_empty_dirs: false,
            show_hidden_dirs: true,
            auto_quiet_chrome: false,
            paragraph_focus: true,
            focus_mode: true,
            typewriter: true,
            auto_pairs: false,
            tab_size: 4,
            line_ending: LineEndingPref::Lf,
            autosave: true,
            system: false,
            media: MediaPreferences {
                storage: ImageStorageMode::S3,
                local_layout: LocalImageLayout::DateSubdir,
                local_custom_dir: "/notes/attachments".into(),
                naming: ImageNamingRule::Uuid,
                load_remote_images: false,
                s3: S3Config {
                    preset: S3PresetId::AliyunOss,
                    endpoint: "https://oss-cn-hangzhou.aliyuncs.com".into(),
                    region: "cn-hangzhou".into(),
                    bucket: "markverse-notes".into(),
                    path_prefix: "img/{YYYY}/{MM}/".into(),
                    public_domain: "https://cdn.example.com".into(),
                    access_key_id: "LTAI5tTestKey".into(),
                    force_path_style: false,
                    fallback_to_local: true,
                },
                picgo_server_url: DEFAULT_PICGO_SERVER_URL.into(),
            },
            ai: AiPreferences {
                enabled: true,
                channels: vec![
                    AiChannelConfig {
                        id: "anthropic".into(),
                        name: "Claude 官方".into(),
                        preset: AiProviderPresetId::Anthropic,
                        protocol: AiProtocol::Anthropic,
                        base_url: "https://api.anthropic.com".into(),
                        enabled: true,
                        models: vec!["claude-sonnet-4-5".into(), "claude-3-5-haiku-latest".into()],
                    },
                    AiChannelConfig {
                        id: "custom-relay".into(),
                        name: "本地代理 3425".into(),
                        preset: AiProviderPresetId::Custom,
                        protocol: AiProtocol::OpenAiCompat,
                        base_url: "http://127.0.0.1:3425/v1".into(),
                        enabled: true,
                        models: vec!["239/qwen4-35b-a3b".into()],
                    },
                ],
                primary_channel_id: "anthropic".into(),
                primary_model: "claude-sonnet-4-5".into(),
                fast_channel_id: "custom-relay".into(),
                fast_model: "239/qwen4-35b-a3b".into(),
                temperature_x100: 30,
                system_prompt:
                    "保持克制简洁的中文技术写作风格\n- 优先使用短句\n- 路径用 C:\\Docs 示例".into(),
                enter_to_send: false,
                save_history: false,
                speech_enabled: false,
            },
            startup_behavior: StartupBehavior::BlankPage,
            close_behavior: CloseBehavior::Minimize,
            global_hotkey_enabled: true,
            global_hotkey: "alt-shift-m".into(),
            autosave_on_blur: true,
            external_change_policy: ExternalChangePolicy::AutoReload,
            multi_tab: false,
            update_auto_check: false,
            update_source: crate::updater::UpdateSource::Cnb,
            update_include_prerelease: false,
            shortcuts: BTreeMap::from([
                ("new_doc".into(), "ctrl-alt-n".into()),
                ("paragraph_focus".into(), "f10".into()),
            ]),
            window_bounds: WindowBoundsPref::new(120, 80, 1280, 820, false),
        };
        let encoded = full.encode();
        assert_eq!(Preferences::parse(&encoded).unwrap(), full);

        // Legacy v1 dark theme migration (`pine` -> `sage` + Dark)
        let legacy_dark =
            "markgo-appearance-v1\ntheme=pine\nprose=16\ncolumn=720\nserif=false\nsystem=false\n";
        let migrated = Preferences::parse(legacy_dark).unwrap();
        assert_eq!(migrated.theme, "sage");
        assert_eq!(migrated.appearance, AppearanceMode::Dark);
        assert_eq!(migrated.sidebar_width, SIDEBAR_WIDTH_DEFAULT);

        // Out-of-range sidebar width must be rejected
        assert!(Preferences::parse("markverse-appearance-v2\nsidebar_width=120\n").is_err());
        assert!(Preferences::parse("markverse-appearance-v2\nsidebar_width=800\n").is_err());
    }

    #[test]
    fn privacy_defaults_and_large_prompt_round_trip() {
        let defaults = Preferences::default();
        assert!(!defaults.media.load_remote_images);
        assert!(!defaults.ai.enabled);

        let mut prefs = Preferences::default();
        prefs.ai.system_prompt = "字".repeat(2048);
        let encoded = prefs.encode();
        let parsed = Preferences::parse(&encoded).unwrap();
        assert_eq!(parsed.ai.system_prompt, prefs.ai.system_prompt);

        let with_future = format!("{encoded}future_flag=true\n");
        assert_eq!(Preferences::parse(&with_future).unwrap(), prefs);
    }

    #[test]
    fn store_write_in_place_survives_transient_error() {
        let dir =
            std::env::temp_dir().join(format!("markverse-prefs-recover-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("appearance.conf");
        let (mut store, mut prefs) = Store::load(path.clone()).unwrap();

        // Create a directory at `path` to force a write failure, then remove it
        // and confirm the same Store still saves cleanly afterward.
        std::fs::create_dir_all(&path).unwrap();
        prefs.focus_mode = true;
        assert!(store.write_in_place(prefs.clone()).is_err());

        std::fs::remove_dir_all(&path).unwrap();
        store.write_in_place(prefs.clone()).unwrap();
        let (_, reloaded) = Store::load(path).unwrap();
        assert!(reloaded.focus_mode);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ui_language_round_trip_and_aliases() {
        for lang in UiLanguage::ALL {
            assert_eq!(UiLanguage::parse(lang.as_str()), Some(lang));
            assert!(!lang.native_name().is_empty());
            let prefs = Preferences {
                language: lang,
                ..Default::default()
            };
            let encoded = prefs.encode();
            let parsed = Preferences::parse(&encoded).unwrap();
            assert_eq!(parsed.language, lang);
        }
        assert_eq!(UiLanguage::parse("zh"), Some(UiLanguage::ZhCn));
        assert_eq!(UiLanguage::parse("zh_Hans"), Some(UiLanguage::ZhCn));
        assert_eq!(UiLanguage::parse("zh-Hans-CN"), Some(UiLanguage::ZhCn));
        assert_eq!(UiLanguage::parse("zh-HK"), Some(UiLanguage::ZhTw));
        assert_eq!(UiLanguage::parse("zh_Hant"), Some(UiLanguage::ZhTw));
        assert_eq!(UiLanguage::parse("zh-Hant-TW"), Some(UiLanguage::ZhTw));
        assert_eq!(UiLanguage::parse("en-US"), Some(UiLanguage::En));
        assert_eq!(UiLanguage::parse("en-AU"), Some(UiLanguage::En));
        assert_eq!(UiLanguage::parse("ja-JP"), Some(UiLanguage::Ja));
        assert_eq!(UiLanguage::parse("ko_KR"), Some(UiLanguage::Ko));
        assert_eq!(UiLanguage::parse("fr-FR"), None);
    }

    #[test]
    fn custom_theme_ids_and_long_cjk_font_names_round_trip() {
        // 40 CJK chars = 120 UTF-8 bytes (>96 bytes, <=96 chars)
        let prefs = Preferences {
            theme: "nord-paper_2".into(),
            ui_font: "思源黑体".repeat(10),
            prose_font_family: "霞鹜文楷".repeat(10),
            code_font_family: "等距更纱黑体".repeat(8),
            ..Preferences::default()
        };
        let encoded = prefs.encode();
        let parsed = Preferences::parse(&encoded).unwrap();
        assert_eq!(parsed.theme, "nord-paper_2");
        assert_eq!(parsed.ui_font, prefs.ui_font);
        assert_eq!(parsed.prose_font_family, prefs.prose_font_family);
        assert_eq!(parsed.code_font_family, prefs.code_font_family);

        // Invalid custom theme IDs are still rejected.
        assert!(Preferences::parse("markverse-appearance-v2\ntheme=\n").is_err());
        assert!(Preferences::parse("markverse-appearance-v2\ntheme=bad theme\n").is_err());
        assert!(Preferences::parse("markverse-appearance-v2\ntheme=../escape\n").is_err());
        assert!(Preferences::parse("markverse-appearance-v2\ntheme=UpperCase\n").is_err());
        let too_long = format!("markverse-appearance-v2\ntheme={}\n", "a".repeat(65));
        assert!(Preferences::parse(&too_long).is_err());
    }

    #[test]
    fn legacy_single_channel_migrates_preserving_keyring_id_and_model() {
        let legacy = "markverse-appearance-v2\n\
            ai_enabled=true\n\
            ai_preset=custom\n\
            ai_base_url=http://127.0.0.1:3425/v1\n\
            ai_model=239/qwen4-35b-a3b\n\
            ai_fast_model=fast/qwen-mini\n";
        let parsed = Preferences::parse(legacy).unwrap();
        assert!(parsed.ai.enabled);
        assert_eq!(parsed.ai.channels.len(), 1);
        let ch = &parsed.ai.channels[0];
        // Preserves `custom` ID so existing OS Keyring secret `ai.custom.api_key` stays bound.
        assert_eq!(ch.id, "custom");
        assert_eq!(ch.preset, AiProviderPresetId::Custom);
        assert_eq!(ch.protocol, AiProtocol::OpenAiCompat);
        assert_eq!(ch.base_url, "http://127.0.0.1:3425/v1");
        assert_eq!(ch.models, vec!["239/qwen4-35b-a3b", "fast/qwen-mini"]);
        assert_eq!(parsed.ai.primary_channel_id, "custom");
        assert_eq!(parsed.ai.primary_model, "239/qwen4-35b-a3b");
        assert_eq!(parsed.ai.fast_channel_id, "custom");
        assert_eq!(parsed.ai.fast_model, "fast/qwen-mini");
    }

    #[test]
    fn aiapi_network_preset_round_trips_with_its_own_address() {
        let preset = AiProviderPresetId::parse("aiapi-network").unwrap();
        assert_eq!(preset.as_str(), "aiapi-network");
        assert_eq!(preset.default_protocol(), AiProtocol::OpenAiCompat);
        assert!(preset.requires_api_key_by_default());
        let mut ai = AiPreferences::default();
        let id = ai
            .add_channel_from_preset(preset, preset.default_display_name())
            .unwrap();
        let channel = ai.channel_mut(&id).unwrap();
        assert_eq!(channel.preset, preset);
        assert_eq!(channel.base_url, "https://api.aiapi.network/v1");
        assert_eq!(ai.primary_channel_id, "deepseek");
    }

    #[test]
    fn multi_channel_cross_binding_and_disable_fallback() {
        let mut ai = AiPreferences::default();
        assert!(ai.resolved_primary().is_none());
        ai.channel_mut("deepseek")
            .unwrap()
            .add_model("deepseek-chat");
        let relay_id = ai
            .add_channel_from_preset(AiProviderPresetId::Custom, "本地中转")
            .unwrap();
        assert_eq!(relay_id, "custom");
        ai.channel_mut(&relay_id)
            .unwrap()
            .add_model("239/qwen4-35b-a3b");
        ai.fast_channel_id = relay_id.clone();
        ai.fast_model = "239/qwen4-35b-a3b".into();

        // Primary resolves to deepseek, fast resolves to custom relay.
        let (p_ch, p_m) = ai.effective_target(false).unwrap();
        assert_eq!(p_ch.id, "deepseek");
        assert_eq!(p_m, "deepseek-chat");
        let (f_ch, f_m) = ai.effective_target(true).unwrap();
        assert_eq!(f_ch.id, "custom");
        assert_eq!(f_m, "239/qwen4-35b-a3b");

        // Disabling the fast channel gracefully falls back to primary.
        ai.channel_mut(&relay_id).unwrap().enabled = false;
        ai.ensure_valid_bindings();
        let (f_ch2, f_m2) = ai.effective_target(true).unwrap();
        assert_eq!(f_ch2.id, "deepseek");
        assert_eq!(f_m2, "deepseek-chat");
    }

    #[test]
    fn line_ending_pref_only_applies_to_new_files() {
        let mixed: std::sync::Arc<str> = std::sync::Arc::from("line1\r\nline2\nline3\r\n");
        let crlf: std::sync::Arc<str> = std::sync::Arc::from("a\r\nb\r\n");
        let lf: std::sync::Arc<str> = std::sync::Arc::from("a\nb\n");

        // Existing files MUST keep their exact original bytes regardless of preference.
        for pref in [
            LineEndingPref::Auto,
            LineEndingPref::Lf,
            LineEndingPref::Crlf,
        ] {
            assert_eq!(
                pref.resolve_for_save(mixed.clone(), false).as_ref(),
                mixed.as_ref()
            );
            assert_eq!(
                pref.resolve_for_save(crlf.clone(), false).as_ref(),
                crlf.as_ref()
            );
            assert_eq!(
                pref.resolve_for_save(lf.clone(), false).as_ref(),
                lf.as_ref()
            );
        }

        // Brand-new files apply explicit Lf / Crlf and keep Auto untouched.
        assert_eq!(
            LineEndingPref::Auto
                .resolve_for_save(mixed.clone(), true)
                .as_ref(),
            mixed.as_ref()
        );
        assert_eq!(
            LineEndingPref::Lf
                .resolve_for_save(mixed.clone(), true)
                .as_ref(),
            "line1\nline2\nline3\n"
        );
        assert_eq!(
            LineEndingPref::Crlf
                .resolve_for_save(mixed.clone(), true)
                .as_ref(),
            "line1\r\nline2\r\nline3\r\n"
        );

        assert_eq!(LineEndingPref::Auto.new_file_eol(), "\n");
        assert_eq!(LineEndingPref::Lf.new_file_eol(), "\n");
        assert_eq!(LineEndingPref::Crlf.new_file_eol(), "\r\n");
    }

    #[test]
    fn window_bounds_round_trip_and_rejects_bogus_coordinates() {
        let wb = WindowBoundsPref::new(-1280, 48, 1200, 780, false).unwrap();
        let mut prefs = Preferences {
            window_bounds: Some(wb),
            ..Default::default()
        };
        let parsed = Preferences::parse(&prefs.encode()).unwrap();
        assert_eq!(parsed.window_bounds, Some(wb));

        let max_wb = WindowBoundsPref::new(100, 80, 1440, 900, true).unwrap();
        prefs.window_bounds = Some(max_wb);
        let parsed_max = Preferences::parse(&prefs.encode()).unwrap();
        assert_eq!(parsed_max.window_bounds, Some(max_wb));

        // Reject Windows minimized / out-of-range / malformed values.
        assert!(WindowBoundsPref::parse("-32000,-32000,160,28,0").is_none());
        assert!(WindowBoundsPref::parse("0,0,200,200,0").is_none());
        assert!(WindowBoundsPref::parse("100,100,1200,800,maybe").is_none());
        assert!(WindowBoundsPref::parse("100,100,1200,800,0,extra").is_none());
    }

    #[test]
    fn local_cli_channels_round_trip_and_builtin_protocols_stay_locked() {
        let mut prefs = Preferences::default();
        let cli_id = prefs
            .ai
            .add_channel_from_preset(AiProviderPresetId::ClaudeCli, "Claude Code CLI")
            .expect("add claude cli");
        let ch = prefs.ai.channel(&cli_id).unwrap();
        assert!(ch.is_local_cli());
        assert!(!ch.requires_api_key());
        assert_eq!(ch.protocol, AiProtocol::LocalCli);
        assert_eq!(ch.effective_cli_command(), "claude");
        assert_eq!(ch.models, vec![LOCAL_CLI_DEFAULT_MODEL.to_owned()]);

        // Tamper with a built-in preset's protocol before encoding: reload must lock it back.
        prefs.ai.channels[0].protocol = AiProtocol::Gemini;
        let encoded = prefs.encode();
        let parsed = Preferences::parse(&encoded).unwrap();
        assert_eq!(parsed.ai.channels[0].preset, AiProviderPresetId::DeepSeek);
        assert_eq!(parsed.ai.channels[0].protocol, AiProtocol::OpenAiCompat);

        let parsed_cli = parsed.ai.channel(&cli_id).unwrap();
        assert_eq!(parsed_cli.preset, AiProviderPresetId::ClaudeCli);
        assert_eq!(parsed_cli.protocol, AiProtocol::LocalCli);
        assert!(!parsed_cli.requires_api_key());
    }
}
