use super::{
    ImagePayload, MediaStore, ProbeResult, StoreContext, StoredImage, expand_local_template,
    generate_filename, payload_sha256_prefix, sanitize_filename_stem,
};
use crate::preferences::{ImageNamingRule, LocalImageLayout};
use chrono::Utc;
use std::{
    path::{Path, PathBuf},
    time::Instant,
};

/// Local filesystem image backend supporting adjacent `assets/`, per-document
/// `{doc}.assets/`, year/month `assets/{YYYY}/{MM}/`, and custom template/absolute
/// directories with configurable naming rules and safe collision handling.
pub struct LocalMediaStore {
    layout: LocalImageLayout,
    custom_dir: String,
    naming: ImageNamingRule,
}

impl LocalMediaStore {
    pub fn new(layout: LocalImageLayout, custom_dir: String, naming: ImageNamingRule) -> Self {
        Self {
            layout,
            custom_dir,
            naming,
        }
    }

    fn doc_stem<'a>(&self, ctx: &'a StoreContext) -> &'a str {
        ctx.doc_path
            .as_ref()
            .and_then(|p| p.file_stem())
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("document")
    }

    fn resolve_target_dir(&self, ctx: &StoreContext) -> Result<(PathBuf, Option<String>), String> {
        if ctx.ephemeral {
            let dir = std::env::temp_dir().join("markverse-preview-assets");
            return Ok((dir, None));
        }

        let doc_dir = ctx
            .doc_path
            .as_ref()
            .and_then(|p| p.parent())
            .map(Path::to_path_buf)
            .or_else(|| ctx.workspace_dir.clone());
        let stem = self.doc_stem(ctx);

        match self.layout {
            LocalImageLayout::AdjacentAssets => {
                if let Some(base) = doc_dir {
                    Ok((base.join("assets"), Some("./assets".to_owned())))
                } else {
                    Ok((default_local_media_dir(), None))
                }
            }
            LocalImageLayout::DocumentAssets => {
                if let Some(base) = doc_dir {
                    let folder_name = format!("{}.assets", sanitize_filename_stem(stem));
                    Ok((base.join(&folder_name), Some(format!("./{folder_name}"))))
                } else {
                    Ok((default_local_media_dir(), None))
                }
            }
            LocalImageLayout::DateSubdir => {
                let now = Utc::now();
                let yyyy = now.format("%Y").to_string();
                let mm = now.format("%m").to_string();
                if let Some(base) = doc_dir {
                    Ok((
                        base.join("assets").join(&yyyy).join(&mm),
                        Some(format!("./assets/{yyyy}/{mm}")),
                    ))
                } else {
                    Ok((default_local_media_dir().join(&yyyy).join(&mm), None))
                }
            }
            LocalImageLayout::CustomDir => {
                let raw = self.custom_dir.trim();
                if raw.is_empty() {
                    Ok((default_local_media_dir(), None))
                } else {
                    let expanded = expand_local_template(raw, stem);
                    let p = PathBuf::from(&expanded);
                    if p.is_absolute() {
                        // If the absolute custom dir happens to be inside doc_dir, emit a clean relative link
                        let rel = doc_dir.as_ref().and_then(|base| {
                            p.strip_prefix(base).ok().map(|r| {
                                let s = r.to_string_lossy().replace('\\', "/");
                                if s.is_empty() {
                                    ".".to_owned()
                                } else {
                                    format!("./{s}")
                                }
                            })
                        });
                        Ok((p, rel))
                    } else if let Some(base) = doc_dir {
                        let cleaned = expanded
                            .trim_start_matches("./")
                            .trim_start_matches(".\\")
                            .trim_end_matches(['/', '\\']);
                        Ok((
                            base.join(cleaned),
                            Some(format!("./{}", cleaned.replace('\\', "/"))),
                        ))
                    } else {
                        let cleaned = expanded
                            .trim_start_matches("./")
                            .trim_start_matches(".\\")
                            .trim_end_matches(['/', '\\']);
                        Ok((default_local_media_dir().join(cleaned), None))
                    }
                }
            }
        }
    }
}

/// Durable platform-standard default local image library directory:
/// - Windows: `%APPDATA%\MarkVerse\images`
/// - macOS: `~/Library/Application Support/MarkVerse/images`
/// - Linux: `$XDG_DATA_HOME/markverse/images` (or `~/.local/share/markverse/images`)
pub fn default_local_media_dir() -> PathBuf {
    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME")
        .map(PathBuf::from)
        .map(|p| p.join("Library/Application Support/MarkVerse/images"));
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("LOCALAPPDATA"))
        .map(PathBuf::from)
        .map(|p| p.join("MarkVerse").join("images"));
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|p| p.join(".local/share"))
        })
        .map(|p| p.join("markverse/images"));

    base.unwrap_or_else(|| std::env::temp_dir().join("markverse-images"))
}

impl MediaStore for LocalMediaStore {
    fn kind(&self) -> &'static str {
        "本地存储"
    }

    fn put(&self, payload: &ImagePayload, ctx: &StoreContext) -> Result<StoredImage, String> {
        let (target_dir, relative_prefix) = self.resolve_target_dir(ctx)?;
        std::fs::create_dir_all(&target_dir)
            .map_err(|e| format!("无法创建本地图片目录（{}）：{e}", target_dir.display()))?;

        let doc_stem = ctx
            .doc_path
            .as_ref()
            .and_then(|p| p.file_stem())
            .and_then(|s| s.to_str());
        let mut file_name = generate_filename(payload, self.naming, doc_stem);
        let mut full_path = target_dir.join(&file_name);

        // Collision safety: if a file with the same name already exists, reuse it only
        // when the bytes are identical; otherwise append a short content-hash suffix so
        // an existing image is never silently overwritten.
        if full_path.is_file() {
            let same_bytes =
                std::fs::read(&full_path).is_ok_and(|existing| existing == payload.bytes);
            if !same_bytes {
                let stem = Path::new(&file_name)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("image");
                let h6 = payload_sha256_prefix(&payload.bytes, 6);
                file_name = format!("{stem}-{h6}.{}", payload.format.extension());
                full_path = target_dir.join(&file_name);
            }
        }

        if !full_path.is_file() {
            std::fs::write(&full_path, &payload.bytes)
                .map_err(|e| format!("保存本地图片失败：{e}"))?;
        }

        let markdown_url = if let Some(rel) = relative_prefix {
            format!("{}/{}", rel.trim_end_matches('/'), file_name)
        } else {
            crate::storage::display_path(&full_path).replace('\\', "/")
        };

        Ok(StoredImage {
            markdown_url,
            alt: payload.alt.clone(),
            local_preview_path: Some(full_path),
            backend_label: self.kind(),
            fell_back_to_local: false,
            warning: None,
        })
    }

    fn probe(&self) -> Result<ProbeResult, String> {
        let started = Instant::now();
        let message = match self.layout {
            LocalImageLayout::AdjacentAssets => "本地存储就绪（文档同级 ./assets/ 目录）".into(),
            LocalImageLayout::DocumentAssets => {
                "本地存储就绪（按文档分目录 ./文档名.assets/）".into()
            }
            LocalImageLayout::DateSubdir => "本地存储就绪（按年月归档 ./assets/年/月/）".into(),
            LocalImageLayout::CustomDir => {
                if self.custom_dir.trim().is_empty() {
                    format!("默认本地图库目录：{}", default_local_media_dir().display())
                } else {
                    format!("自定义本地目录：{}", self.custom_dir.trim())
                }
            }
        };
        Ok(ProbeResult {
            ok: true,
            message,
            latency_ms: started.elapsed().as_millis() as u64,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::MediaFormat;

    #[test]
    fn local_store_supports_layouts_naming_rules_and_collision_safety() {
        let dir = std::env::temp_dir().join(format!("mv-media-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let doc = dir.join("笔记.md");

        let payload = ImagePayload {
            bytes: b"\x89PNG\r\n\x1a\nfake-png-content".to_vec(),
            format: MediaFormat::Png,
            alt: "架构图".into(),
            original_name: Some("架构图.png".into()),
        };
        let ctx = StoreContext {
            doc_path: Some(doc),
            workspace_dir: Some(dir.clone()),
            ephemeral: false,
        };

        // 1. AdjacentAssets + DateHash deduplicates identical bytes
        let store = LocalMediaStore::new(
            LocalImageLayout::AdjacentAssets,
            String::new(),
            ImageNamingRule::DateHash,
        );
        let first = store.put(&payload, &ctx).unwrap();
        assert!(first.markdown_url.starts_with("./assets/"));
        assert!(first.markdown_url.ends_with(".png"));
        assert!(first.local_preview_path.as_ref().unwrap().is_file());
        let second = store.put(&payload, &ctx).unwrap();
        assert_eq!(first.markdown_url, second.markdown_url);

        // 2. DocumentAssets + DocPrefix
        let doc_store = LocalMediaStore::new(
            LocalImageLayout::DocumentAssets,
            String::new(),
            ImageNamingRule::DocPrefix,
        );
        let doc_res = doc_store.put(&payload, &ctx).unwrap();
        assert!(doc_res.markdown_url.starts_with("./笔记.assets/笔记-"));

        // 3. DateSubdir + Uuid
        let date_store = LocalMediaStore::new(
            LocalImageLayout::DateSubdir,
            String::new(),
            ImageNamingRule::Uuid,
        );
        let uuid_res = date_store.put(&payload, &ctx).unwrap();
        assert!(uuid_res.markdown_url.starts_with("./assets/"));
        let uuid_stem = Path::new(&uuid_res.markdown_url)
            .file_stem()
            .unwrap()
            .to_str()
            .unwrap();
        assert_eq!(uuid_stem.len(), 36);
        assert_eq!(&uuid_stem[14..15], "4");

        // 4. CustomDir with template + OriginalName collision safety
        let custom_store = LocalMediaStore::new(
            LocalImageLayout::CustomDir,
            "./imgs/{doc}/{YYYY}".into(),
            ImageNamingRule::OriginalName,
        );
        let orig_a = custom_store.put(&payload, &ctx).unwrap();
        assert!(orig_a.markdown_url.contains("./imgs/笔记/"));
        assert!(orig_a.markdown_url.ends_with("/架构图.png"));

        let mut payload_b = payload.clone();
        payload_b.bytes = b"\x89PNG\r\n\x1a\ndifferent-png-content".to_vec();
        let orig_b = custom_store.put(&payload_b, &ctx).unwrap();
        assert_ne!(orig_a.markdown_url, orig_b.markdown_url);
        assert!(orig_b.markdown_url.contains("架构图-"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
