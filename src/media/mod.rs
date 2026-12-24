//! Extensible image & media asset pipeline for MarkVerse.
//!
//! Designed around clean Strategy + Registry boundaries so new storage backends
//! (Local, S3-compatible, WebDAV, GitHub, etc.) plug in without changing UI
//! or document transaction logic.

pub mod cache;
#[cfg(feature = "desktop")]
mod clipboard;
pub mod local;
pub mod picgo;
pub mod s3;

use crate::{
    preferences::{ImageNamingRule, ImageStorageMode, MediaPreferences},
    secrets::{S3_SECRET_ACCESS_KEY, SecretStore},
};
use chrono::Utc;
use sha2::{Digest, Sha256};
use std::{
    collections::hash_map::RandomState,
    hash::{BuildHasher, Hasher},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

pub use cache::{RemoteImageCache, RemoteImageState};
#[cfg(feature = "desktop")]
pub use clipboard::PastedImage;
pub use local::{LocalMediaStore, default_local_media_dir};
pub use picgo::PicGoMediaStore;
pub use s3::{S3_PRESETS, S3MediaStore, S3Preset, s3_preset};

/// Maximum accepted image payload size (20 MiB) to keep memory and disk bounded.
pub const MAX_IMAGE_BYTES: usize = 20 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaFormat {
    Png,
    Jpeg,
    Webp,
    Gif,
    Svg,
}

impl MediaFormat {
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Webp => "webp",
            Self::Gif => "gif",
            Self::Svg => "svg",
        }
    }

    pub const fn mime_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Webp => "image/webp",
            Self::Gif => "image/gif",
            Self::Svg => "image/svg+xml",
        }
    }

    /// Sniff format from magic bytes first, then fall back to filename extension.
    pub fn sniff(bytes: &[u8], file_name: Option<&str>) -> Option<Self> {
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Some(Self::Png);
        }
        if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
            return Some(Self::Jpeg);
        }
        if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
            return Some(Self::Webp);
        }
        if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
            return Some(Self::Gif);
        }
        let head = std::str::from_utf8(&bytes[..bytes.len().min(512)]).ok();
        if let Some(s) = head {
            let trimmed = s.trim_start_matches('\u{feff}').trim_start();
            if trimmed.starts_with("<svg")
                || (trimmed.starts_with("<?xml") && trimmed.contains("<svg"))
            {
                return Some(Self::Svg);
            }
        }
        file_name.and_then(Self::from_path_str)
    }

    pub fn from_path_str(path: &str) -> Option<Self> {
        let ext = Path::new(path)
            .extension()
            .and_then(|e| e.to_str())?
            .to_ascii_lowercase();
        match ext.as_str() {
            "png" => Some(Self::Png),
            "jpg" | "jpeg" => Some(Self::Jpeg),
            "webp" => Some(Self::Webp),
            "gif" => Some(Self::Gif),
            "svg" => Some(Self::Svg),
            _ => None,
        }
    }
}

/// Returns `true` if `path` has a supported image file extension.
pub fn is_image_path(path: &Path) -> bool {
    path.to_str().and_then(MediaFormat::from_path_str).is_some()
}

/// Raw image bytes + metadata passed into a [`MediaStore`].
#[derive(Clone, Debug)]
pub struct ImagePayload {
    pub bytes: Vec<u8>,
    pub format: MediaFormat,
    pub alt: String,
    pub original_name: Option<String>,
}

impl ImagePayload {
    pub fn from_file(path: &Path) -> Result<Self, String> {
        let meta = std::fs::metadata(path).map_err(|e| format!("无法读取图片信息：{e}"))?;
        if meta.len() as usize > MAX_IMAGE_BYTES {
            return Err("图片体积超过 20 MB 上限，请压缩后再插入".into());
        }
        let bytes = std::fs::read(path).map_err(|e| format!("无法读取图片文件：{e}"))?;
        let name = path.file_name().and_then(|n| n.to_str()).map(str::to_owned);
        let format = MediaFormat::sniff(&bytes, name.as_deref())
            .ok_or_else(|| "不支持的图片格式（支持 PNG / JPG / WebP / GIF / SVG）".to_owned())?;
        let alt = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("image")
            .to_owned();
        Ok(Self {
            bytes,
            format,
            alt,
            original_name: name,
        })
    }
}

/// Document & runtime context needed to resolve relative asset paths safely.
static MEDIA_LANG: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub fn set_media_language(lang: crate::preferences::UiLanguage) {
    let code = match lang {
        crate::preferences::UiLanguage::ZhCn => 0,
        crate::preferences::UiLanguage::ZhTw => 1,
        crate::preferences::UiLanguage::En => 2,
        crate::preferences::UiLanguage::Ja => 3,
        crate::preferences::UiLanguage::Ko => 4,
    };
    MEDIA_LANG.store(code, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn media_is_zh() -> bool {
    matches!(MEDIA_LANG.load(std::sync::atomic::Ordering::Relaxed), 0 | 1)
}

pub(crate) fn msg_zh_en<'a>(zh: &'a str, en: &'a str) -> &'a str {
    if media_is_zh() { zh } else { en }
}

#[derive(Clone, Debug, Default)]
pub struct StoreContext {
    pub doc_path: Option<PathBuf>,
    pub workspace_dir: Option<PathBuf>,
    pub ephemeral: bool,
}

/// Result returned after storing an image in a backend.
#[derive(Clone, Debug)]
pub struct StoredImage {
    pub markdown_url: String,
    pub alt: String,
    pub local_preview_path: Option<PathBuf>,
    pub backend_label: &'static str,
    pub fell_back_to_local: bool,
    pub warning: Option<String>,
}

/// Result of testing connectivity for a [`MediaStore`] backend.
#[derive(Clone, Debug)]
pub struct ProbeResult {
    pub ok: bool,
    pub message: String,
    pub latency_ms: u64,
}

/// Extensible Strategy trait for all MarkVerse image storage backends.
pub trait MediaStore: Send + Sync {
    fn kind(&self) -> &'static str;
    fn put(&self, payload: &ImagePayload, ctx: &StoreContext) -> Result<StoredImage, String>;
    fn probe(&self) -> Result<ProbeResult, String>;
}

/// Generates a deterministic, deduplicated filename `{YYYYMMDD}-{sha256_prefix8}.{ext}`.
pub fn content_hash_filename(bytes: &[u8], format: MediaFormat) -> String {
    let hash8 = payload_sha256_prefix(bytes, 8);
    let date = Utc::now().format("%Y%m%d");
    format!("{date}-{hash8}.{}", format.extension())
}

/// First `hex_chars` lowercase hex characters of SHA-256(`bytes`).
pub fn payload_sha256_prefix(bytes: &[u8], hex_chars: usize) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hex::encode(hasher.finalize());
    digest[..hex_chars.min(digest.len())].to_owned()
}

/// Generate a pure-Rust RFC 4122 UUID v4 string without extra external dependencies.
pub fn generate_uuid_v4(salt: &[u8]) -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let mut r1 = RandomState::new().build_hasher();
    r1.write_u64(seq);
    let mut r2 = RandomState::new().build_hasher();
    r2.write_u128(nanos);

    let mut hasher = Sha256::new();
    hasher.update(nanos.to_le_bytes());
    hasher.update(seq.to_le_bytes());
    hasher.update(std::process::id().to_le_bytes());
    hasher.update(r1.finish().to_le_bytes());
    hasher.update(r2.finish().to_le_bytes());
    hasher.update(salt);
    let digest = hasher.finalize();

    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    bytes[6] = (bytes[6] & 0x0f) | 0x40; // version 4
    bytes[8] = (bytes[8] & 0x3f) | 0x80; // RFC 4122 variant

    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15]
    )
}

/// Sanitize a filename stem (preserving CJK and alphanumeric characters while stripping
/// path separators and OS-forbidden punctuation).
pub fn sanitize_filename_stem(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut last_dash = false;
    for ch in raw.trim().chars() {
        if matches!(
            ch,
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0'
        ) || ch.is_control()
            || ch.is_whitespace()
        {
            if !last_dash && !out.is_empty() {
                out.push('-');
                last_dash = true;
            }
        } else {
            out.push(ch);
            last_dash = false;
        }
        if out.chars().count() >= 64 {
            break;
        }
    }
    let trimmed = out.trim_matches(['-', '.', ' ']).to_owned();
    if trimmed.is_empty() {
        "image".into()
    } else {
        trimmed
    }
}

/// Generate a saved image filename according to the user's [`ImageNamingRule`].
pub fn generate_filename(
    payload: &ImagePayload,
    rule: ImageNamingRule,
    doc_stem: Option<&str>,
) -> String {
    let ext = payload.format.extension();
    let now = Utc::now();
    match rule {
        ImageNamingRule::DateHash => content_hash_filename(&payload.bytes, payload.format),
        ImageNamingRule::Uuid => format!("{}.{ext}", generate_uuid_v4(&payload.bytes)),
        ImageNamingRule::OriginalName => {
            let raw_stem = payload
                .original_name
                .as_deref()
                .and_then(|n| Path::new(n).file_stem())
                .and_then(|s| s.to_str())
                .filter(|s| !s.trim().is_empty())
                .or_else(|| {
                    let alt = payload.alt.trim();
                    (!alt.is_empty() && alt != "图片" && alt != "image").then_some(alt)
                });
            if let Some(stem) = raw_stem {
                format!("{}.{ext}", sanitize_filename_stem(stem))
            } else {
                // Clipboard screenshot without an original filename falls back to clean timestamp
                let ts = now.format("%Y%m%d-%H%M%S");
                let h4 = payload_sha256_prefix(&payload.bytes, 4);
                format!("image-{ts}-{h4}.{ext}")
            }
        }
        ImageNamingRule::Timestamp => {
            let ts = now.format("%Y%m%d-%H%M%S");
            let h4 = payload_sha256_prefix(&payload.bytes, 4);
            format!("{ts}-{h4}.{ext}")
        }
        ImageNamingRule::DocPrefix => {
            let prefix = doc_stem
                .filter(|s| !s.trim().is_empty())
                .map(sanitize_filename_stem)
                .unwrap_or_else(|| "note".into());
            let h8 = payload_sha256_prefix(&payload.bytes, 8);
            format!("{prefix}-{h8}.{ext}")
        }
    }
}

/// Expands date & document placeholders (`{YYYY}`, `{MM}`, `{DD}`, `{doc}`, `{filename}`)
/// inside a local directory template.
pub fn expand_local_template(template: &str, doc_stem: &str) -> String {
    let now = Utc::now();
    let safe_doc = sanitize_filename_stem(doc_stem);
    template
        .replace("{YYYY}", &now.format("%Y").to_string())
        .replace("{MM}", &now.format("%m").to_string())
        .replace("{DD}", &now.format("%d").to_string())
        .replace("{doc}", &safe_doc)
        .replace("{filename}", &safe_doc)
}

/// Live Markdown snippet preview for the Settings panel using the exact same rules
/// as [`LocalMediaStore`].
pub fn preview_local_markdown_path(
    prefs: &MediaPreferences,
    sample_doc_stem: &str,
    sample_image_name: &str,
) -> String {
    let now = Utc::now();
    let yyyy = now.format("%Y").to_string();
    let mm = now.format("%m").to_string();
    let ymd = now.format("%Y%m%d").to_string();
    let hms = now.format("%H%M%S").to_string();

    let dir_prefix = match prefs.local_layout {
        crate::preferences::LocalImageLayout::AdjacentAssets => "./assets".to_owned(),
        crate::preferences::LocalImageLayout::DocumentAssets => {
            format!("./{}.assets", sanitize_filename_stem(sample_doc_stem))
        }
        crate::preferences::LocalImageLayout::DateSubdir => {
            format!("./assets/{yyyy}/{mm}")
        }
        crate::preferences::LocalImageLayout::CustomDir => {
            let raw = prefs.local_custom_dir.trim();
            if raw.is_empty() {
                default_local_media_dir()
                    .to_string_lossy()
                    .replace('\\', "/")
                    .trim_end_matches('/')
                    .to_owned()
            } else {
                let expanded = expand_local_template(raw, sample_doc_stem);
                let norm = expanded.replace('\\', "/");
                if Path::new(&expanded).is_absolute() {
                    norm.trim_end_matches('/').to_owned()
                } else {
                    let cleaned = norm.trim_start_matches("./").trim_end_matches('/');
                    format!("./{cleaned}")
                }
            }
        }
    };

    let stem = Path::new(sample_image_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("架构图");
    let filename = match prefs.naming {
        ImageNamingRule::DateHash => format!("{ymd}-a1b2c3d4.png"),
        ImageNamingRule::Uuid => "550e8400-e29b-41d4-a716-446655440000.png".to_owned(),
        ImageNamingRule::OriginalName => format!("{}.png", sanitize_filename_stem(stem)),
        ImageNamingRule::Timestamp => format!("{ymd}-{hms}-a1b2.png"),
        ImageNamingRule::DocPrefix => {
            format!("{}-a1b2c3d4.png", sanitize_filename_stem(sample_doc_stem))
        }
    };

    format!("![{stem}]({dir_prefix}/{filename})")
}

/// Expands date placeholders (`{YYYY}`, `{MM}`, `{DD}`) inside an object key prefix.
pub fn expand_path_prefix(prefix: &str) -> String {
    let now = Utc::now();
    let expanded = prefix
        .replace("{YYYY}", &now.format("%Y").to_string())
        .replace("{MM}", &now.format("%m").to_string())
        .replace("{DD}", &now.format("%d").to_string());
    let trimmed = expanded.trim().trim_matches('/');
    if trimmed.is_empty() {
        String::new()
    } else {
        format!("{trimmed}/")
    }
}

/// Coordinates active backend construction, secret lookup, and graceful S3 -> Local fallback.
pub struct MediaManager;

impl MediaManager {
    pub fn build_store(
        prefs: &MediaPreferences,
        secrets: &Arc<dyn SecretStore>,
    ) -> Result<Box<dyn MediaStore>, String> {
        match prefs.storage {
            ImageStorageMode::Local => Ok(Box::new(LocalMediaStore::new(
                prefs.local_layout,
                prefs.local_custom_dir.clone(),
                prefs.naming,
            ))),
            ImageStorageMode::S3 => {
                let secret_key = secrets
                    .get(S3_SECRET_ACCESS_KEY)?
                    .unwrap_or_default()
                    .trim()
                    .to_owned();
                Ok(Box::new(S3MediaStore::new(
                    prefs.s3.clone(),
                    secret_key,
                    prefs.naming,
                )))
            }
            ImageStorageMode::PicGo => Ok(Box::new(PicGoMediaStore::new(
                prefs.picgo_server_url.clone(),
                prefs.naming,
            ))),
        }
    }

    /// Store an image using the active preference.
    ///
    /// Cloud upload errors are surfaced directly to the caller so the user can explicitly
    /// choose whether to fix hosting settings or save the image locally instead of silently
    /// mixing local paths into a cloud-backed document.
    pub fn store_image(
        prefs: &MediaPreferences,
        secrets: &Arc<dyn SecretStore>,
        payload: &ImagePayload,
        ctx: &StoreContext,
    ) -> Result<StoredImage, String> {
        if payload.bytes.is_empty() {
            return Err(msg_zh_en("图片数据为空", "Image payload is empty").into());
        }
        if payload.bytes.len() > MAX_IMAGE_BYTES {
            return Err("图片体积超过 20 MB 上限，请压缩后再插入".into());
        }
        let primary = Self::build_store(prefs, secrets)?;
        primary.put(payload, ctx)
    }

    /// Probe the currently configured S3 backend directly.
    pub fn probe_s3(
        prefs: &MediaPreferences,
        secrets: &Arc<dyn SecretStore>,
    ) -> Result<ProbeResult, String> {
        let secret_key = secrets
            .get(S3_SECRET_ACCESS_KEY)?
            .unwrap_or_default()
            .trim()
            .to_owned();
        let store = S3MediaStore::new(prefs.s3.clone(), secret_key, prefs.naming);
        store.probe()
    }

    /// Probe the currently configured PicGo / PicList HTTP Server with zero side effects.
    pub fn probe_picgo(prefs: &MediaPreferences) -> Result<ProbeResult, String> {
        let store = PicGoMediaStore::new(prefs.picgo_server_url.clone(), prefs.naming);
        store.probe()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffs_common_image_formats_by_magic_bytes() {
        assert_eq!(
            MediaFormat::sniff(b"\x89PNG\r\n\x1a\nxxxx", None),
            Some(MediaFormat::Png)
        );
        assert_eq!(
            MediaFormat::sniff(&[0xFF, 0xD8, 0xFF, 0xE0], None),
            Some(MediaFormat::Jpeg)
        );
        assert_eq!(
            MediaFormat::sniff(b"RIFF\x00\x00\x00\x00WEBPxxxx", None),
            Some(MediaFormat::Webp)
        );
        assert_eq!(
            MediaFormat::sniff(b"GIF89a...", None),
            Some(MediaFormat::Gif)
        );
        assert_eq!(
            MediaFormat::sniff(b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>", None),
            Some(MediaFormat::Svg)
        );
    }

    #[test]
    fn content_hash_filename_is_deterministic_for_identical_bytes() {
        let a = content_hash_filename(b"hello-image", MediaFormat::Png);
        let b = content_hash_filename(b"hello-image", MediaFormat::Png);
        let c = content_hash_filename(b"other-image", MediaFormat::Png);
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert!(a.ends_with(".png"));
    }
}
