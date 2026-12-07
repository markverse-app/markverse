//! Versioned, bounded settings; native migration uses a separate settings file.
use crate::storage::{self, FileSnapshot};
use std::{io, path::PathBuf, sync::Arc};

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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageStorageMode {
    Local,
    S3,
}

impl ImageStorageMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::S3 => "s3",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "local" => Some(Self::Local),
            "s3" => Some(Self::S3),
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
            fallback_to_local: true,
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
        }
    }
}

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
    Ollama,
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
            Self::Ollama => "ollama",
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
            "ollama" | "local" => Some(Self::Ollama),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }
}

/// Non-secret AI assistant configuration persisted in `appearance.conf`.
/// API keys are stored separately per preset in the OS Keyring via [`crate::secrets::SecretStore`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiPreferences {
    pub enabled: bool,
    pub preset: AiProviderPresetId,
    /// Optional override for the provider's base URL (empty = preset default).
    pub base_url: String,
    /// Primary model ID for chat & inline rewriting (empty = preset default).
    pub model: String,
    /// Optional lightweight model ID for fast inline continuation (empty = reuse `model`).
    pub fast_model: String,
    /// Sampling temperature scaled by 100 (`0..=200`, e.g. `70` = 0.70).
    pub temperature_x100: u16,
    /// Optional custom writing style / system guidance appended to MarkVerse's editorial prompt.
    pub system_prompt: String,
}

impl Default for AiPreferences {
    fn default() -> Self {
        Self {
            enabled: false,
            preset: AiProviderPresetId::DeepSeek,
            base_url: String::new(),
            model: String::new(),
            fast_model: String::new(),
            temperature_x100: 70,
            system_prompt: String::new(),
        }
    }
}

/// Bounded resizable sidebar width in DIP (min / default / max).
pub const SIDEBAR_WIDTH_MIN: u16 = 200;
pub const SIDEBAR_WIDTH_DEFAULT: u16 = 264;
pub const SIDEBAR_WIDTH_MAX: u16 = 460;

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
    /// Reading column width in DIP (`640` | `720` | `840` | `960`).
    pub column: u16,
    /// Resizable file sidebar width in DIP (`SIDEBAR_WIDTH_MIN..=SIDEBAR_WIDTH_MAX`).
    pub sidebar_width: u16,

    // ── Reading & Preview ───────────────────────────────────────────────────
    pub open_in_preview: bool,
    pub reading_ribbon: bool,
    pub toc_auto_open: bool,
    pub hide_md_ext: bool,
    pub prune_empty_dirs: bool,

    // ── Writing ─────────────────────────────────────────────────────────────
    pub auto_quiet_chrome: bool,
    pub paragraph_focus: bool,
    pub focus_mode: bool,
    pub typewriter: bool,
    pub auto_pairs: bool,
    /// Code-block Tab indentation width (`2` | `4`).
    pub tab_size: u8,

    // ── Files ───────────────────────────────────────────────────────────────
    pub line_ending: LineEndingPref,
    /// Automatically save named, non-conflicting dirty documents after typing idle.
    pub autosave: bool,

    // ── Media & Image Storage ───────────────────────────────────────────────
    pub media: MediaPreferences,

    // ── AI Writing Assistant ────────────────────────────────────────────────
    pub ai: AiPreferences,

    // ── Software Updates ────────────────────────────────────────────────────
    pub update_source: crate::updater::UpdateSource,
    pub update_include_prerelease: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            theme: "paper".into(),
            appearance: AppearanceMode::Light,
            system: false,
            language: UiLanguage::ZhCn,
            ui_scale: 13,
            ui_font: String::new(),
            prose_font: ProseFont::System,
            prose_font_family: String::new(),
            code_font_family: String::new(),
            serif: false,
            prose: 16,
            line_height_x100: 168,
            code_size: 14,
            column: 720,
            sidebar_width: SIDEBAR_WIDTH_DEFAULT,
            open_in_preview: false,
            reading_ribbon: true,
            toc_auto_open: true,
            hide_md_ext: true,
            prune_empty_dirs: true,
            auto_quiet_chrome: true,
            paragraph_focus: false,
            focus_mode: false,
            typewriter: false,
            auto_pairs: true,
            tab_size: 2,
            line_ending: LineEndingPref::Auto,
            autosave: false,
            media: MediaPreferences::default(),
            ai: AiPreferences::default(),
            update_source: crate::updater::UpdateSource::GitHub,
            update_include_prerelease: true,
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
        for line in lines {
            if line.trim().is_empty() {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                return Err(io::Error::other("外观配置格式不正确"));
            };
            match key {
                "theme" => {
                    let Some((canonical, was_dark_only)) = normalize_legacy_theme(value) else {
                        return Err(io::Error::other("未知主题配置，保留原文件"));
                    };
                    result.theme = canonical.into();
                    legacy_dark_theme = was_dark_only;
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
                    if !(12..=14).contains(&result.ui_scale) {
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
                "column" => {
                    result.column = value.parse().map_err(io::Error::other)?;
                    if ![640, 720, 840, 960].contains(&result.column) {
                        return Err(io::Error::other("阅读宽度超出范围"));
                    }
                }
                "sidebar_width" => {
                    result.sidebar_width = value.parse().map_err(io::Error::other)?;
                    if !(SIDEBAR_WIDTH_MIN..=SIDEBAR_WIDTH_MAX).contains(&result.sidebar_width) {
                        return Err(io::Error::other("侧边栏宽度超出范围"));
                    }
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
                "hide_md_ext" => result.hide_md_ext = value.parse().map_err(io::Error::other)?,
                "prune_empty_dirs" => {
                    result.prune_empty_dirs = value.parse().map_err(io::Error::other)?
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
                "media_s3_path_style" => {
                    result.media.s3.force_path_style = value.parse().map_err(io::Error::other)?;
                }
                "media_s3_fallback_local" => {
                    result.media.s3.fallback_to_local = value.parse().map_err(io::Error::other)?;
                }
                "ai_enabled" => {
                    result.ai.enabled = value.parse().map_err(io::Error::other)?;
                }
                "ai_preset" => {
                    result.ai.preset = AiProviderPresetId::parse(value)
                        .ok_or_else(|| io::Error::other("未知 AI 服务商预设"))?;
                }
                "ai_base_url" => {
                    if !valid_setting_str(value) {
                        return Err(io::Error::other("AI 接口地址配置无效"));
                    }
                    result.ai.base_url = value.to_owned();
                }
                "ai_model" => {
                    if !valid_setting_str(value) {
                        return Err(io::Error::other("AI 主模型配置无效"));
                    }
                    result.ai.model = value.to_owned();
                }
                "ai_fast_model" => {
                    if !valid_setting_str(value) {
                        return Err(io::Error::other("AI 续写模型配置无效"));
                    }
                    result.ai.fast_model = value.to_owned();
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
                "update_source" => {
                    result.update_source = crate::updater::UpdateSource::parse(value)
                        .ok_or_else(|| io::Error::other("未知软件更新源"))?;
                }
                "update_include_prerelease" => {
                    result.update_include_prerelease = value.parse().map_err(io::Error::other)?;
                }
                _ => {
                    log::warn!("ignoring unknown preference key: {key}");
                }
            }
        }
        if !explicit_appearance && !result.system && legacy_dark_theme {
            result.appearance = AppearanceMode::Dark;
        }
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
        format!(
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
column={}\n\
sidebar_width={}\n\
open_in_preview={}\n\
reading_ribbon={}\n\
toc_auto_open={}\n\
hide_md_ext={}\n\
prune_empty_dirs={}\n\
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
ai_enabled={}\n\
ai_preset={}\n\
ai_base_url={}\n\
ai_model={}\n\
ai_fast_model={}\n\
ai_temperature={}\n\
ai_system_prompt={}\n\
update_source={}\n\
update_include_prerelease={}\n",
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
            self.column,
            self.sidebar_width
                .clamp(SIDEBAR_WIDTH_MIN, SIDEBAR_WIDTH_MAX),
            self.open_in_preview,
            self.reading_ribbon,
            self.toc_auto_open,
            self.hide_md_ext,
            self.prune_empty_dirs,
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
            self.ai.enabled,
            self.ai.preset.as_str(),
            sanitize_setting_str(&self.ai.base_url),
            sanitize_setting_str(&self.ai.model),
            sanitize_setting_str(&self.ai.fast_model),
            self.ai.temperature_x100.min(200),
            encode_multiline_setting(&self.ai.system_prompt),
            self.update_source.as_str(),
            self.update_include_prerelease,
        )
        .into()
    }
}

fn valid_font_name(value: &str) -> bool {
    value.len() <= 96 && !value.chars().any(|c| c.is_control())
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
    config_base().map(|p| p.join("MarkVerse/native/appearance.conf"))
}

/// Directory for user-supplied custom theme palettes (`*.toml`).
pub fn themes_dir() -> Option<PathBuf> {
    config_base().map(|p| p.join("MarkVerse/themes"))
}

/// Legacy MarkGo settings path checked read-only when upgrading to MarkVerse.
pub fn legacy_path() -> Option<PathBuf> {
    config_base().map(|p| p.join("MarkGo/native/appearance.conf"))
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
            column: 960,
            sidebar_width: 320,
            open_in_preview: false,
            reading_ribbon: false,
            toc_auto_open: false,
            hide_md_ext: false,
            prune_empty_dirs: false,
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
            },
            ai: AiPreferences {
                enabled: true,
                preset: AiProviderPresetId::Anthropic,
                base_url: "https://api.anthropic.com".into(),
                model: "claude-sonnet-4-5".into(),
                fast_model: "claude-3-5-haiku-latest".into(),
                temperature_x100: 30,
                system_prompt:
                    "保持克制简洁的中文技术写作风格\n- 优先使用短句\n- 路径用 C:\\Docs 示例".into(),
            },
            update_source: crate::updater::UpdateSource::Cnb,
            update_include_prerelease: false,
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
        assert_eq!(UiLanguage::parse("zh-HK"), Some(UiLanguage::ZhTw));
        assert_eq!(UiLanguage::parse("zh_Hant"), Some(UiLanguage::ZhTw));
        assert_eq!(UiLanguage::parse("en-US"), Some(UiLanguage::En));
        assert_eq!(UiLanguage::parse("ja-JP"), Some(UiLanguage::Ja));
        assert_eq!(UiLanguage::parse("ko_KR"), Some(UiLanguage::Ko));
        assert_eq!(UiLanguage::parse("fr-FR"), None);
    }
}
