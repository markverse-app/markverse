use super::{
    ImagePayload, MediaStore, ProbeResult, StoreContext, StoredImage, content_hash_filename,
};
use crate::preferences::LocalImageLayout;
use std::{
    path::{Path, PathBuf},
    time::Instant,
};

/// Local filesystem image backend supporting adjacent `assets/`, per-document
/// `{doc}.assets/`, and custom attachment directories with SHA-256 deduplication.
pub struct LocalMediaStore {
    layout: LocalImageLayout,
    custom_dir: String,
}

impl LocalMediaStore {
    pub fn new(layout: LocalImageLayout, custom_dir: String) -> Self {
        Self { layout, custom_dir }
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

        match self.layout {
            LocalImageLayout::AdjacentAssets => {
                if let Some(base) = doc_dir {
                    Ok((base.join("assets"), Some("./assets".to_owned())))
                } else {
                    Ok((draft_assets_dir(), None))
                }
            }
            LocalImageLayout::DocumentAssets => {
                if let Some(base) = doc_dir {
                    let stem = ctx
                        .doc_path
                        .as_ref()
                        .and_then(|p| p.file_stem())
                        .and_then(|s| s.to_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or("document");
                    let folder_name = format!("{stem}.assets");
                    Ok((base.join(&folder_name), Some(format!("./{folder_name}"))))
                } else {
                    Ok((draft_assets_dir(), None))
                }
            }
            LocalImageLayout::CustomDir => {
                let raw = self.custom_dir.trim();
                if raw.is_empty() {
                    if let Some(base) = doc_dir {
                        Ok((base.join("assets"), Some("./assets".to_owned())))
                    } else {
                        Ok((draft_assets_dir(), None))
                    }
                } else {
                    let p = PathBuf::from(raw);
                    if p.is_absolute() {
                        Ok((p, None))
                    } else if let Some(base) = doc_dir {
                        let cleaned = raw.trim_start_matches("./").trim_start_matches(".\\");
                        Ok((
                            base.join(cleaned),
                            Some(format!("./{}", cleaned.replace('\\', "/"))),
                        ))
                    } else {
                        Ok((draft_assets_dir(), None))
                    }
                }
            }
        }
    }
}

fn draft_assets_dir() -> PathBuf {
    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME")
        .map(PathBuf::from)
        .map(|p| p.join("Library/Caches/MarkVerse/draft-assets"));
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|p| p.join("MarkVerse/draft-assets"));
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|p| p.join(".cache"))
        })
        .map(|p| p.join("markverse/draft-assets"));

    base.unwrap_or_else(|| std::env::temp_dir().join("markverse-draft-assets"))
}

impl MediaStore for LocalMediaStore {
    fn kind(&self) -> &'static str {
        "本地存储"
    }

    fn put(&self, payload: &ImagePayload, ctx: &StoreContext) -> Result<StoredImage, String> {
        let (target_dir, relative_prefix) = self.resolve_target_dir(ctx)?;
        std::fs::create_dir_all(&target_dir)
            .map_err(|e| format!("无法创建本地图片目录（{}）：{e}", target_dir.display()))?;

        let file_name = content_hash_filename(&payload.bytes, payload.format);
        let full_path = target_dir.join(&file_name);

        // Deduplicate by content hash: avoid rewriting an identical file
        if !full_path.is_file() {
            std::fs::write(&full_path, &payload.bytes)
                .map_err(|e| format!("保存本地图片失败：{e}"))?;
        }

        let markdown_url = if let Some(rel) = relative_prefix {
            format!("{}/{}", rel.trim_end_matches('/'), file_name)
        } else {
            full_path.to_string_lossy().replace('\\', "/")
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
            LocalImageLayout::CustomDir => {
                if self.custom_dir.trim().is_empty() {
                    "未填写自定义目录，将默认使用 ./assets/".into()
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
    fn local_store_writes_deduplicated_adjacent_and_document_assets() {
        let dir = std::env::temp_dir().join(format!("mv-media-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let doc = dir.join("笔记.md");

        let payload = ImagePayload {
            bytes: b"\x89PNG\r\n\x1a\nfake-png-content".to_vec(),
            format: MediaFormat::Png,
            alt: "架构图".into(),
            original_name: Some("arch.png".into()),
        };
        let ctx = StoreContext {
            doc_path: Some(doc),
            workspace_dir: Some(dir.clone()),
            ephemeral: false,
        };

        let store = LocalMediaStore::new(LocalImageLayout::AdjacentAssets, String::new());
        let first = store.put(&payload, &ctx).unwrap();
        assert!(first.markdown_url.starts_with("./assets/"));
        assert!(first.markdown_url.ends_with(".png"));
        assert!(first.local_preview_path.as_ref().unwrap().is_file());

        // Second insert of identical bytes reuses exact same path
        let second = store.put(&payload, &ctx).unwrap();
        assert_eq!(first.markdown_url, second.markdown_url);

        // DocumentAssets layout
        let doc_store = LocalMediaStore::new(LocalImageLayout::DocumentAssets, String::new());
        let doc_res = doc_store.put(&payload, &ctx).unwrap();
        assert!(doc_res.markdown_url.starts_with("./笔记.assets/"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
