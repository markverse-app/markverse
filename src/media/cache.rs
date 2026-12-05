//! Thread-safe remote HTTPS image cache with bounded local disk persistence.
//!
//! Keeps scrolling smooth and avoids repeated network fetches when opening
//! documents containing remote or S3-hosted images.

#[cfg(feature = "desktop")]
use super::{MAX_IMAGE_BYTES, MediaFormat};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
};

#[cfg(feature = "desktop")]
const MAX_CACHE_BYTES: u64 = 150 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoteImageState {
    Idle,
    Loading,
    Ready(PathBuf),
    Failed(String),
}

/// Shared remote image cache owned by the desktop workbench and read by writers.
#[derive(Clone)]
pub struct RemoteImageCache {
    dir: PathBuf,
    states: Arc<Mutex<HashMap<String, RemoteImageState>>>,
}

impl RemoteImageCache {
    pub fn new(ephemeral: bool) -> Self {
        let dir = if ephemeral {
            std::env::temp_dir().join("markverse-preview-remote-cache")
        } else {
            default_cache_dir()
        };
        Self {
            dir,
            states: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn state(&self, url: &str) -> RemoteImageState {
        let guard = match self.states.lock() {
            Ok(g) => g,
            Err(_) => return RemoteImageState::Idle,
        };
        if let Some(st) = guard.get(url) {
            return st.clone();
        }
        drop(guard);

        // Fast disk hit check for already-cached images across restarts
        if let Some(hit) = self.find_on_disk(url) {
            if let Ok(mut g) = self.states.lock() {
                g.insert(url.to_owned(), RemoteImageState::Ready(hit.clone()));
            }
            return RemoteImageState::Ready(hit);
        }
        RemoteImageState::Idle
    }

    /// Marks `url` as `Loading` if currently `Idle` (or `Failed` when `force_retry` is true).
    /// Returns `true` if the caller should spawn a background fetch worker.
    pub fn begin_fetch(&self, url: &str, force_retry: bool) -> bool {
        if !is_allowed_remote_url(url) {
            return false;
        }
        let Ok(mut g) = self.states.lock() else {
            return false;
        };
        match g.get(url) {
            Some(RemoteImageState::Loading) | Some(RemoteImageState::Ready(_)) => false,
            Some(RemoteImageState::Failed(_)) if !force_retry => false,
            _ => {
                g.insert(url.to_owned(), RemoteImageState::Loading);
                true
            }
        }
    }

    /// Blocking worker fetch — always invoke on a background executor thread.
    #[cfg(feature = "desktop")]
    pub fn fetch_blocking(&self, url: &str) -> RemoteImageState {
        let result = self.download_to_disk(url);
        let next = match result {
            Ok(path) => RemoteImageState::Ready(path),
            Err(err) => RemoteImageState::Failed(err),
        };
        if let Ok(mut g) = self.states.lock() {
            g.insert(url.to_owned(), next.clone());
        }
        next
    }

    #[cfg(feature = "desktop")]
    fn download_to_disk(&self, url: &str) -> Result<PathBuf, String> {
        if !is_allowed_remote_url(url) {
            return Err("仅支持加载 HTTP/HTTPS 远程图片".into());
        }
        if let Some(existing) = self.find_on_disk(url) {
            return Ok(existing);
        }

        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(std::time::Duration::from_secs(20)))
            .http_status_as_error(false)
            .build()
            .into();

        let encoded_url = url::Url::parse(url)
            .map(|u| u.to_string())
            .unwrap_or_else(|_| url.to_owned());

        let mut resp = agent
            .get(&encoded_url)
            .call()
            .map_err(|e| format!("远程图片下载失败：{e}"))?;

        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(format!("远程图片服务器返回 HTTP {status}"));
        }

        let bytes = resp
            .body_mut()
            .with_config()
            .limit(MAX_IMAGE_BYTES as u64)
            .read_to_vec()
            .map_err(|e| format!("读取远程图片内容失败：{e}"))?;

        let url_path = url.split('?').next().unwrap_or(url);
        let format = MediaFormat::sniff(&bytes, Some(url_path))
            .ok_or_else(|| "远程响应不是受支持的图片格式".to_owned())?;

        std::fs::create_dir_all(&self.dir).map_err(|e| format!("创建图片缓存目录失败：{e}"))?;
        let key = url_hash(url);
        let final_path = self.dir.join(format!("{key}.{}", format.extension()));
        let tmp_path = self.dir.join(format!("{key}.tmp"));
        std::fs::write(&tmp_path, &bytes).map_err(|e| format!("写入图片缓存失败：{e}"))?;
        let _ = std::fs::rename(&tmp_path, &final_path);
        prune_cache_dir(&self.dir, MAX_CACHE_BYTES);
        Ok(final_path)
    }

    fn find_on_disk(&self, url: &str) -> Option<PathBuf> {
        let key = url_hash(url);
        for ext in ["png", "jpg", "webp", "gif", "svg"] {
            let p = self.dir.join(format!("{key}.{ext}"));
            if p.is_file() {
                return Some(p);
            }
        }
        None
    }
}

pub fn is_allowed_remote_url(url: &str) -> bool {
    url.starts_with("https://")
}

fn url_hash(url: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(url.as_bytes());
    hex::encode(hasher.finalize())[..24].to_owned()
}

fn default_cache_dir() -> PathBuf {
    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME")
        .map(PathBuf::from)
        .map(|p| p.join("Library/Caches/MarkVerse/remote-images"));
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|p| p.join("MarkVerse/remote-images"));
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|p| p.join(".cache"))
        })
        .map(|p| p.join("markverse/remote-images"));

    base.unwrap_or_else(|| std::env::temp_dir().join("markverse-remote-images"))
}

#[cfg(feature = "desktop")]
fn prune_cache_dir(dir: &PathBuf, max_bytes: u64) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(PathBuf, u64, std::time::SystemTime)> = Vec::new();
    let mut total = 0u64;
    for entry in entries.flatten() {
        let path = entry.path();
        if let Ok(meta) = entry.metadata()
            && meta.is_file()
        {
            let size = meta.len();
            total = total.saturating_add(size);
            let mtime = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
            files.push((path, size, mtime));
        }
    }
    if total <= max_bytes {
        return;
    }
    files.sort_by_key(|(_, _, t)| *t);
    for (path, size, _) in files {
        if total <= max_bytes * 4 / 5 {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(size);
        }
    }
}
