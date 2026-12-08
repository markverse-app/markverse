//! Pure-Rust software updater core for MarkVerse.
//!
//! Supports dual update channels:
//! - **Official (GitHub)**: `https://api.github.com/repos/markverse-app/markverse/releases`
//! - **CNB Mirror (China)**: `https://cnb.cool/xddcode/markverse/-/releases`
//!
//! Version parsing, SemVer comparison, JSON release parsing, platform asset
//! selection, and SHA-256 checksum parsing are pure Rust with zero UI coupling
//! so they run under `--no-default-features` unit tests. Network fetching and
//! streaming download live behind `#[cfg(feature = "desktop")]`.

use serde_json::Value;
use std::cmp::Ordering;
#[cfg(feature = "desktop")]
use std::{
    io::{Read, Write},
    path::PathBuf,
};

pub const GITHUB_RELEASES_API: &str =
    "https://api.github.com/repos/markverse-app/markverse/releases?per_page=20";
pub const GITHUB_RELEASES_ATOM: &str = "https://github.com/markverse-app/markverse/releases.atom";
pub const GITHUB_RELEASES_WEB: &str = "https://github.com/markverse-app/markverse/releases";
const GITHUB_ORIGIN: &str = "https://github.com";

pub const CNB_RELEASES_API: &str =
    "https://cnb.cool/xddcode/markverse/-/releases?page=1&page_size=20";
pub const CNB_RELEASES_WEB: &str = "https://cnb.cool/xddcode/markverse/-/releases";
const CNB_ORIGIN: &str = "https://cnb.cool";

/// Current compiled package version (e.g. `"0.1.0"`).
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Update source channel selectable by the user in Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UpdateSource {
    /// Official GitHub Releases.
    #[default]
    GitHub,
    /// CNB.cool China mirror (`cnb.cool/xddcode/markverse`).
    Cnb,
}

impl UpdateSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::GitHub => "github",
            Self::Cnb => "cnb",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "github" | "official" => Some(Self::GitHub),
            "cnb" | "mirror" => Some(Self::Cnb),
            _ => None,
        }
    }

    pub fn releases_api_url(self) -> &'static str {
        match self {
            Self::GitHub => GITHUB_RELEASES_API,
            Self::Cnb => CNB_RELEASES_API,
        }
    }

    pub fn releases_web_url(self) -> &'static str {
        match self {
            Self::GitHub => GITHUB_RELEASES_WEB,
            Self::Cnb => CNB_RELEASES_WEB,
        }
    }

    pub fn host_label(self) -> &'static str {
        match self {
            Self::GitHub => "github.com/markverse-app/markverse",
            Self::Cnb => "cnb.cool/xddcode/markverse",
        }
    }
}

/// Downloadable release attachment (installer, archive, or checksum file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseAsset {
    pub name: String,
    pub download_url: String,
    pub size: u64,
}

/// Normalized release entry parsed from either GitHub or CNB Releases API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub name: String,
    pub body: String,
    pub prerelease: bool,
    pub published_at: String,
    pub html_url: String,
    pub assets: Vec<ReleaseAsset>,
}

impl ReleaseInfo {
    /// Short `YYYY-MM-DD` publication date extracted from ISO-8601 timestamp.
    pub fn short_date(&self) -> &str {
        if self.published_at.len() >= 10 && self.published_at.is_char_boundary(10) {
            &self.published_at[..10]
        } else if let Some((idx, _)) = self.published_at.char_indices().nth(10) {
            &self.published_at[..idx]
        } else {
            &self.published_at
        }
    }

    /// SemVer parsed from `tag_name`.
    pub fn version(&self) -> Option<SemVer> {
        SemVer::parse(&self.tag_name)
    }

    /// Best matching installer/archive asset for the current OS & architecture.
    pub fn current_platform_asset(&self) -> Option<&ReleaseAsset> {
        select_platform_asset(&self.assets, std::env::consts::OS, std::env::consts::ARCH)
    }

    /// Optional `SHA256SUMS.txt` asset for download integrity verification.
    pub fn sha256sums_asset(&self) -> Option<&ReleaseAsset> {
        self.assets
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt"))
    }
}

/// Semantic version with SemVer 2.0 pre-release precedence (`0.1.0-beta.1 < 0.1.0`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Vec<PreIdent>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreIdent {
    Num(u64),
    Alpha(String),
}

impl Ord for PreIdent {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Num(a), Self::Num(b)) => a.cmp(b),
            (Self::Num(_), Self::Alpha(_)) => Ordering::Less,
            (Self::Alpha(_), Self::Num(_)) => Ordering::Greater,
            (Self::Alpha(a), Self::Alpha(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PreIdent {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl SemVer {
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim().trim_start_matches(['v', 'V']);
        let without_build = s.split('+').next()?;
        let (core, pre_part) = match without_build.split_once('-') {
            Some((c, p)) => (c, Some(p)),
            None => (without_build, None),
        };
        let mut nums = core.split('.');
        let major = nums.next()?.parse::<u64>().ok()?;
        let minor = nums.next()?.parse::<u64>().ok()?;
        let patch = nums.next().unwrap_or("0").parse::<u64>().ok()?;
        let pre = match pre_part {
            Some(p) if !p.is_empty() => p
                .split('.')
                .map(|seg| match seg.parse::<u64>() {
                    Ok(n) => PreIdent::Num(n),
                    Err(_) => PreIdent::Alpha(seg.to_ascii_lowercase()),
                })
                .collect(),
            _ => Vec::new(),
        };
        Some(Self {
            major,
            minor,
            patch,
            pre,
        })
    }

    pub fn current() -> Self {
        Self::parse(CURRENT_VERSION).unwrap_or(Self {
            major: 0,
            minor: 1,
            patch: 0,
            pre: Vec::new(),
        })
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                // Stable release has higher precedence than any pre-release of the same core version.
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self.pre.cmp(&other.pre),
            })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Parse a GitHub or CNB Releases JSON payload into normalized `ReleaseInfo` items.
pub fn parse_releases_json(source: UpdateSource, raw: &str) -> Result<Vec<ReleaseInfo>, String> {
    let val: Value = serde_json::from_str(raw).map_err(|e| format!("Invalid release JSON: {e}"))?;
    let arr = if let Some(a) = val.as_array() {
        a
    } else if let Some(a) = val.get("data").and_then(Value::as_array) {
        a
    } else if let Some(a) = val.get("releases").and_then(Value::as_array) {
        a
    } else {
        return Err("Unexpected releases response format".into());
    };

    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let is_draft = item
            .get("draft")
            .or_else(|| item.get("is_draft"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if is_draft {
            continue;
        }
        let tag_name = item
            .get("tag_name")
            .and_then(Value::as_str)
            .or_else(|| {
                item.get("tag_ref")
                    .and_then(Value::as_str)
                    .map(|r| r.strip_prefix("refs/tags/").unwrap_or(r))
            })
            .unwrap_or("")
            .trim()
            .to_owned();
        if tag_name.is_empty() {
            continue;
        }
        let name = item
            .get("name")
            .or_else(|| item.get("title"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&tag_name)
            .to_owned();
        let body = item
            .get("body")
            .and_then(Value::as_str)
            .unwrap_or("")
            .replace("\r\n", "\n");
        let prerelease = item
            .get("prerelease")
            .or_else(|| item.get("is_prerelease"))
            .and_then(Value::as_bool)
            .unwrap_or_else(|| tag_name.contains('-'));
        let published_at = item
            .get("published_at")
            .or_else(|| item.get("created_at"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let html_url = item
            .get("html_url")
            .and_then(Value::as_str)
            .filter(|s| is_allowed_update_url(s))
            .map(str::to_owned)
            .unwrap_or_else(|| match source {
                UpdateSource::GitHub => format!("{GITHUB_RELEASES_WEB}/tag/{tag_name}"),
                UpdateSource::Cnb => format!("{CNB_RELEASES_WEB}/tag/{tag_name}"),
            });

        let mut assets = Vec::new();
        if let Some(raw_assets) = item.get("assets").and_then(Value::as_array) {
            for a in raw_assets {
                let aname = a
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_owned();
                if aname.is_empty() {
                    continue;
                }
                let raw_url = a
                    .get("browser_download_url")
                    .or_else(|| a.get("url"))
                    .or_else(|| a.get("path"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                let download_url = if is_allowed_update_url(raw_url) {
                    raw_url.to_owned()
                } else if raw_url.starts_with('/') && source == UpdateSource::Cnb {
                    let candidate = format!("{CNB_ORIGIN}{raw_url}");
                    if is_allowed_update_url(&candidate) {
                        candidate
                    } else {
                        continue;
                    }
                } else {
                    continue;
                };
                let size = a
                    .get("size")
                    .or_else(|| a.get("size_in_byte"))
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                assets.push(ReleaseAsset {
                    name: aname,
                    download_url,
                    size,
                });
            }
        }

        out.push(ReleaseInfo {
            tag_name,
            name,
            body,
            prerelease,
            published_at,
            html_url,
            assets,
        });
    }
    Ok(out)
}

/// Select the best candidate release that is strictly newer than `current`
/// (respecting `include_prerelease`).
pub fn find_latest_update<'a>(
    releases: &'a [ReleaseInfo],
    current: &SemVer,
    include_prerelease: bool,
) -> Option<&'a ReleaseInfo> {
    releases
        .iter()
        .filter(|r| include_prerelease || !r.prerelease)
        .filter_map(|r| r.version().map(|v| (v, r)))
        .filter(|(v, _)| v > current)
        .max_by(|(va, _), (vb, _)| va.cmp(vb))
        .map(|(_, r)| r)
}

/// Pick the preferred installer or archive asset for `(os, arch)`.
pub fn select_platform_asset<'a>(
    assets: &'a [ReleaseAsset],
    os: &str,
    arch: &str,
) -> Option<&'a ReleaseAsset> {
    let find_suffix = |suffix: &str| {
        assets
            .iter()
            .find(|a| a.name.to_ascii_lowercase().ends_with(suffix))
    };
    match os {
        "windows" => find_suffix("windows-x64-setup.exe")
            .or_else(|| find_suffix("windows-x64.zip"))
            .or_else(|| find_suffix(".exe")),
        "macos" => {
            if arch == "aarch64" {
                find_suffix("macos-arm64.zip")
                    .or_else(|| find_suffix("macos-arm64.dmg"))
                    .or_else(|| find_suffix("macos-universal.zip"))
                    .or_else(|| find_suffix("macos-universal.dmg"))
            } else if arch == "x86_64" {
                find_suffix("macos-x64.zip")
                    .or_else(|| find_suffix("macos-x64.dmg"))
                    .or_else(|| find_suffix("macos-universal.zip"))
                    .or_else(|| find_suffix("macos-universal.dmg"))
            } else {
                None
            }
        }
        "linux" => match arch {
            "x86_64" => find_suffix("linux-x64.tar.gz"),
            "aarch64" => find_suffix("linux-arm64.tar.gz"),
            _ => None,
        },
        _ => None,
    }
}

/// Lookup an expected SHA-256 hex digest for `filename` inside a `SHA256SUMS.txt` file.
pub fn lookup_sha256sum(sums_text: &str, filename: &str) -> Option<String> {
    for line in sums_text.lines() {
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else { continue };
        let Some(name) = parts.next() else { continue };
        let clean_name = name.trim_start_matches('*');
        if hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
            && clean_name.eq_ignore_ascii_case(filename)
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

/// Format a byte count into a human-readable MB/KB label.
pub fn format_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

/// Fetch release list from the selected update source (blocking — run on worker thread).
#[cfg(feature = "desktop")]
pub fn fetch_releases_blocking(source: UpdateSource) -> Result<Vec<ReleaseInfo>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(15)))
        .https_only(true)
        .http_status_as_error(false)
        .build()
        .into();

    let accept = match source {
        UpdateSource::GitHub => "application/vnd.github+json",
        UpdateSource::Cnb => "application/vnd.cnb.web+json",
    };

    let mut resp = agent
        .get(source.releases_api_url())
        .header("Accept", accept)
        .header(
            "User-Agent",
            concat!("MarkVerse/", env!("CARGO_PKG_VERSION")),
        )
        .call()
        .map_err(|e| format!("Network error: {e}"))?;

    let status = resp.status().as_u16();
    let body = resp
        .body_mut()
        .with_config()
        .limit(2 * 1024 * 1024)
        .read_to_string()
        .map_err(|e| format!("Failed reading response: {e}"))?;

    if !(200..300).contains(&status) {
        if source == UpdateSource::GitHub && matches!(status, 403 | 429) {
            return fetch_github_releases_atom_fallback(&agent);
        }
        return Err(format!("HTTP {status}"));
    }

    parse_releases_json(source, &body)
}

/// Fallback for GitHub when `api.github.com` returns 403/429 (unauthenticated IP rate limit).
/// Uses `github.com/.../releases.atom` + `releases/expanded_assets/{tag}`, which are not
/// subject to the 60 req/hr REST API quota.
#[cfg(feature = "desktop")]
fn fetch_github_releases_atom_fallback(agent: &ureq::Agent) -> Result<Vec<ReleaseInfo>, String> {
    let mut resp = agent
        .get(GITHUB_RELEASES_ATOM)
        .header("Accept", "application/atom+xml, application/xml")
        .header(
            "User-Agent",
            concat!("MarkVerse/", env!("CARGO_PKG_VERSION")),
        )
        .call()
        .map_err(|e| format!("Network error: {e}"))?;

    let status = resp.status().as_u16();
    let xml = resp
        .body_mut()
        .with_config()
        .limit(2 * 1024 * 1024)
        .read_to_string()
        .map_err(|e| format!("Failed reading feed: {e}"))?;

    if !(200..300).contains(&status) {
        return Err(format!("HTTP {status}"));
    }

    let mut releases = parse_github_releases_atom(&xml)?;
    let current = SemVer::parse(CURRENT_VERSION);

    // Populate downloadable assets for releases newer than current (cap at 3 requests).
    let mut fetched = 0usize;
    for rel in &mut releases {
        let is_newer = current
            .as_ref()
            .zip(rel.version().as_ref())
            .is_some_and(|(cur, v)| v > cur);
        if !is_newer && fetched > 0 {
            continue;
        }
        if fetched >= 3 {
            break;
        }
        if sanitize_tag_for_dir(&rel.tag_name).is_err()
            || rel.tag_name.contains(['/', '\\', '?', '#'])
        {
            continue;
        }
        let url = format!("{GITHUB_RELEASES_WEB}/expanded_assets/{}", rel.tag_name);
        if let Ok(mut a_resp) = agent
            .get(&url)
            .header(
                "User-Agent",
                concat!("MarkVerse/", env!("CARGO_PKG_VERSION")),
            )
            .call()
            && (200..300).contains(&a_resp.status().as_u16())
            && let Ok(html) = a_resp
                .body_mut()
                .with_config()
                .limit(1024 * 1024)
                .read_to_string()
        {
            rel.assets = parse_github_expanded_assets(&html);
        }
        fetched += 1;
    }

    Ok(releases)
}

/// Parse GitHub's public `releases.atom` XML feed into normalized `ReleaseInfo` items.
pub fn parse_github_releases_atom(xml: &str) -> Result<Vec<ReleaseInfo>, String> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<entry>") {
        rest = &rest[start + "<entry>".len()..];
        let Some(end) = rest.find("</entry>") else {
            break;
        };
        let entry = &rest[..end];
        rest = &rest[end + "</entry>".len()..];

        let href = extract_attr(entry, "<link", "href").unwrap_or_default();
        let tag_from_href = href
            .rsplit_once("/releases/tag/")
            .map(|(_, t)| t.trim())
            .filter(|t| !t.is_empty());
        let id_text = extract_xml_tag(entry, "id").unwrap_or_default();
        let tag_from_id = id_text
            .rsplit('/')
            .next()
            .map(str::trim)
            .filter(|t| !t.is_empty());

        let Some(tag_raw) = tag_from_href.or(tag_from_id) else {
            continue;
        };
        let tag_name = decode_xml_entities(tag_raw);
        if tag_name.is_empty() {
            continue;
        }

        let title = extract_xml_tag(entry, "title")
            .map(decode_xml_entities)
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| tag_name.clone());

        let published_at = extract_xml_tag(entry, "updated")
            .map(|s| s.trim().to_owned())
            .unwrap_or_default();

        let body = extract_xml_tag(entry, "content")
            .map(|raw| html_fragment_to_text(&decode_xml_entities(raw)))
            .unwrap_or_default();

        let decoded_href = decode_xml_entities(&href);
        let html_url = if is_allowed_update_url(&decoded_href) {
            decoded_href
        } else {
            format!("{GITHUB_RELEASES_WEB}/tag/{tag_name}")
        };

        let prerelease = tag_name.contains('-');
        out.push(ReleaseInfo {
            tag_name,
            name: title,
            body,
            prerelease,
            published_at,
            html_url,
            assets: Vec::new(),
        });
    }
    Ok(out)
}

/// Extract downloadable release assets from GitHub's `releases/expanded_assets/{tag}` HTML fragment.
pub fn parse_github_expanded_assets(html: &str) -> Vec<ReleaseAsset> {
    let mut assets = Vec::new();
    let mut rest = html;
    let needle = "href=\"/";
    while let Some(pos) = rest.find(needle) {
        rest = &rest[pos + "href=\"".len()..];
        let Some(end) = rest.find('"') else { break };
        let path = &rest[..end];
        rest = &rest[end + 1..];

        if !path.contains("/releases/download/") {
            continue;
        }
        let Some(name) = path.rsplit('/').next().filter(|n| !n.is_empty()) else {
            continue;
        };
        let download_url = format!("{GITHUB_ORIGIN}{path}");
        if !is_allowed_update_url(&download_url) {
            continue;
        }
        if assets
            .iter()
            .any(|a: &ReleaseAsset| a.download_url == download_url)
        {
            continue;
        }
        assets.push(ReleaseAsset {
            name: name.to_owned(),
            download_url,
            size: 0,
        });
    }
    assets
}

fn extract_xml_tag<'a>(src: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}");
    let start = src.find(&open)?;
    let after_open = &src[start + open.len()..];
    // Ensure tag boundary (space, `>`, or `/`).
    let first = after_open.as_bytes().first().copied()?;
    if !matches!(first, b'>' | b' ' | b'\t' | b'\n' | b'\r' | b'/') {
        return None;
    }
    let gt = after_open.find('>')?;
    if after_open[..gt].ends_with('/') {
        return Some("");
    }
    let content_start = &after_open[gt + 1..];
    let close = format!("</{tag}>");
    let end = content_start.find(&close)?;
    Some(&content_start[..end])
}

fn extract_attr(src: &str, element_prefix: &str, attr: &str) -> Option<String> {
    let start = src.find(element_prefix)?;
    let tag_slice = &src[start..];
    let gt = tag_slice.find('>')?;
    let tag_head = &tag_slice[..gt];
    let key = format!("{attr}=\"");
    let a_start = tag_head.find(&key)?;
    let val_rest = &tag_head[a_start + key.len()..];
    let a_end = val_rest.find('"')?;
    Some(val_rest[..a_end].to_owned())
}

fn decode_xml_entities(input: &str) -> String {
    input
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn html_fragment_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut chars = html.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '<' {
            let mut tag = String::new();
            for tc in chars.by_ref() {
                if tc == '>' {
                    break;
                }
                tag.push(tc);
            }
            let lower = tag.trim().to_ascii_lowercase();
            if lower.starts_with("li") && !lower.starts_with("link") {
                if !out.ends_with('\n') && !out.is_empty() {
                    out.push('\n');
                }
                out.push_str("- ");
            } else if (lower.starts_with("br")
                || lower.starts_with("/p")
                || lower.starts_with("/li")
                || lower.starts_with("/h")
                || lower.starts_with("/div"))
                && !out.ends_with('\n')
                && !out.is_empty()
            {
                out.push('\n');
            }
        } else {
            out.push(c);
        }
    }
    out.lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}

/// Local cache directory for downloaded update installers/archives.
#[cfg(feature = "desktop")]
pub fn updates_cache_dir() -> PathBuf {
    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME")
        .map(PathBuf::from)
        .map(|p| p.join("Library/Caches/MarkVerse/updates"));
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|p| p.join("MarkVerse/updates"));
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .map(|p| p.join("markverse/updates"));
    base.unwrap_or_else(|| std::env::temp_dir().join("markverse-updates"))
}

/// Stream-download a release asset to disk with live progress reporting and
/// optional `SHA256SUMS.txt` integrity verification (blocking — run on worker).
/// Validate that an update URL uses HTTPS on a trusted release host.
pub fn is_allowed_update_url(raw: &str) -> bool {
    let Some(rest) = raw.strip_prefix("https://") else {
        return false;
    };
    let (authority, path) = match rest.find(['/', '?', '#']) {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };
    if authority.is_empty() || authority.contains('@') || authority.contains('\\') {
        return false;
    }
    let host = authority
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match host.as_str() {
        "github.com" => path.starts_with("/markverse-app/markverse/"),
        "api.github.com" => path.starts_with("/repos/markverse-app/markverse/"),
        "cnb.cool" => path.starts_with("/xddcode/markverse/"),
        "githubusercontent.com" => true,
        h if h.ends_with(".githubusercontent.com") => true,
        h if h.ends_with(".cnb.cool") => true,
        _ => false,
    }
}

/// Sanitize a release tag into a safe single-segment directory name.
pub fn sanitize_tag_for_dir(tag: &str) -> Result<String, String> {
    let safe_tag: String = tag
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if safe_tag.is_empty() || safe_tag == "." || safe_tag == ".." || safe_tag.contains("..") {
        return Err("Invalid release tag".into());
    }
    Ok(safe_tag)
}

#[cfg(feature = "desktop")]
pub fn download_release_asset_blocking<F>(
    tag: &str,
    asset: &ReleaseAsset,
    sha256sums_url: Option<&str>,
    cancel: &std::sync::atomic::AtomicBool,
    mut on_progress: F,
) -> Result<PathBuf, String>
where
    F: FnMut(u64, u64),
{
    use sha2::{Digest, Sha256};

    if cancel.load(std::sync::atomic::Ordering::Acquire) {
        return Err("cancelled".into());
    }

    if !is_allowed_update_url(&asset.download_url) {
        return Err("Untrusted or non-HTTPS update download URL".into());
    }

    let sums_url = sha256sums_url
        .filter(|u| is_allowed_update_url(u))
        .ok_or_else(|| {
            "Release is missing SHA256SUMS.txt; refusing unverified update".to_owned()
        })?;

    let safe_tag = sanitize_tag_for_dir(tag)?;
    let safe_name = std::path::Path::new(&asset.name)
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| "Invalid asset filename".to_owned())?;

    let dir = updates_cache_dir().join(safe_tag);
    std::fs::create_dir_all(&dir).map_err(|e| format!("Failed creating update directory: {e}"))?;
    let final_path = dir.join(safe_name);
    let tmp_path = dir.join(format!("{safe_name}.part"));

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(300)))
        .https_only(true)
        .http_status_as_error(false)
        .build()
        .into();

    let mut sums_resp = agent
        .get(sums_url)
        .header(
            "User-Agent",
            concat!("MarkVerse/", env!("CARGO_PKG_VERSION")),
        )
        .call()
        .map_err(|e| format!("Failed fetching SHA256SUMS.txt: {e}"))?;
    let sums_status = sums_resp.status().as_u16();
    if !(200..300).contains(&sums_status) {
        return Err(format!(
            "Failed fetching SHA256SUMS.txt: HTTP {sums_status}"
        ));
    }
    let sums_txt = sums_resp
        .body_mut()
        .with_config()
        .limit(128 * 1024)
        .read_to_string()
        .map_err(|e| format!("Failed reading SHA256SUMS.txt: {e}"))?;
    let expected_sha = lookup_sha256sum(&sums_txt, safe_name)
        .ok_or_else(|| format!("SHA256SUMS.txt does not contain checksum for {safe_name}"))?;

    // Reuse an already-downloaded file if its streamed SHA-256 matches.
    const MAX_UPDATE_BYTES: u64 = 512 * 1024 * 1024;
    if final_path.is_file()
        && let Ok(Some((got, len))) = sha256_file_streaming(&final_path, MAX_UPDATE_BYTES)
        && got.eq_ignore_ascii_case(&expected_sha)
    {
        on_progress(len, len);
        return Ok(final_path);
    }

    let mut resp = agent
        .get(&asset.download_url)
        .header(
            "User-Agent",
            concat!("MarkVerse/", env!("CARGO_PKG_VERSION")),
        )
        .call()
        .map_err(|e| format!("Download request failed: {e}"))?;

    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(format!("Download failed: HTTP {status}"));
    }

    let total = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(asset.size);

    struct PartGuard {
        path: PathBuf,
        active: bool,
    }
    impl Drop for PartGuard {
        fn drop(&mut self) {
            if self.active {
                let _ = std::fs::remove_file(&self.path);
            }
        }
    }

    let mut reader = resp.body_mut().as_reader();
    let mut part_guard = PartGuard {
        path: tmp_path.clone(),
        active: false,
    };
    let mut file =
        std::fs::File::create(&tmp_path).map_err(|e| format!("Failed creating temp file: {e}"))?;
    part_guard.active = true;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 32 * 1024];
    let mut downloaded = 0u64;

    loop {
        if cancel.load(std::sync::atomic::Ordering::Acquire) {
            return Err("cancelled".into());
        }
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("Download read error: {e}"))?;
        if n == 0 {
            break;
        }
        downloaded = downloaded.saturating_add(n as u64);
        if downloaded > MAX_UPDATE_BYTES {
            return Err("Update package exceeds 512 MB safety limit".into());
        }
        file.write_all(&buf[..n])
            .map_err(|e| format!("Write error: {e}"))?;
        hasher.update(&buf[..n]);
        on_progress(downloaded, total.max(downloaded));
    }
    file.flush().map_err(|e| format!("Flush error: {e}"))?;
    drop(file);

    let got = hex::encode(hasher.finalize());
    if !got.eq_ignore_ascii_case(&expected_sha) {
        return Err(format!(
            "SHA-256 verification failed (expected {}, got {})",
            &expected_sha[..12],
            &got[..12]
        ));
    }

    if final_path.exists() {
        let _ = std::fs::remove_file(&final_path);
    }
    std::fs::rename(&tmp_path, &final_path)
        .map_err(|e| format!("Failed finalizing update file: {e}"))?;
    part_guard.active = false;

    Ok(final_path)
}

#[cfg(feature = "desktop")]
fn sha256_file_streaming(
    path: &std::path::Path,
    max_bytes: u64,
) -> std::io::Result<Option<(String, u64)>> {
    use sha2::{Digest, Sha256};

    let meta = std::fs::metadata(path)?;
    if !meta.is_file() || meta.len() > max_bytes {
        return Ok(None);
    }
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 32 * 1024];
    let mut total = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        if total > max_bytes {
            return Ok(None);
        }
        hasher.update(&buf[..n]);
    }
    Ok(Some((hex::encode(hasher.finalize()), total)))
}

/// Result of handing off a verified update package for installation.
#[cfg(feature = "desktop")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallOutcome {
    /// A silent installer / atomic replacer has been spawned and will relaunch
    /// the new version once this process exits. Caller should flush & quit now.
    Restarting,
    /// An interactive installer or archive was opened/left for manual install.
    HandedOff,
}

/// Apply a verified downloaded update package seamlessly across platforms:
/// - **Windows `.exe`**: spawns a detached helper that waits for this PID to
///   exit cleanly, then runs Inno Setup (`/SILENT /NORESTART /SP- /CLOSEAPPLICATIONS`)
///   showing the install progress bar, replacing `markverse.exe` without file-lock
///   conflicts, and relaunching the new version automatically via `[Run]`.
/// - **Windows `.zip`**: extracts portable bundle and spawns a detached helper
///   that waits for this PID, atomically swaps `markverse.exe` (with rollback),
///   and relaunches.
/// - **macOS `.zip`**: when running from a writable `.app` bundle, extracts via
///   `ditto` and atomically swaps `MarkVerse.app` (with rollback) and relaunches;
///   otherwise opens the `.dmg`/`.zip` via `open`.
/// - **Linux `.tar.gz`**: extracts and atomically renames the new `markverse`
///   binary over the running executable (when writable) and spawns it.
#[cfg(feature = "desktop")]
pub fn apply_downloaded_update(path: &std::path::Path) -> Result<InstallOutcome, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    #[cfg(target_os = "windows")]
    {
        if ext == "exe" {
            let parent = path
                .parent()
                .ok_or_else(|| "Invalid update path".to_owned())?;
            let script_path = parent.join("_run_installer.ps1");
            let pid = std::process::id();
            let esc_ps = |s: &str| s.replace('\'', "''");
            let esc = |p: &std::path::Path| esc_ps(&crate::storage::display_path(p));
            let mut inno_args = vec![
                "'/SILENT'".to_owned(),
                "'/NORESTART'".to_owned(),
                "'/SP-'".to_owned(),
                "'/CLOSEAPPLICATIONS'".to_owned(),
            ];
            if let Ok(cur_exe) = std::env::current_exe()
                && let Some(target_dir) = windows_inno_target_dir(&cur_exe)
            {
                let dir_str = crate::storage::display_path(&target_dir);
                inno_args.push(format!("'/DIR=\"{}\"'", esc_ps(&dir_str)));
                if is_dir_writable(&target_dir) {
                    inno_args.push("'/CURRENTUSER'".to_owned());
                } else {
                    inno_args.push("'/ALLUSERS'".to_owned());
                }
            }
            let arg_list = inno_args.join(", ");
            let script = format!(
                "\u{FEFF}$ErrorActionPreference = 'Stop'\n\
                 $pidToWait = {pid}\n\
                 for ($i = 0; $i -lt 120; $i++) {{\n\
                     if (-not (Get-Process -Id $pidToWait -ErrorAction SilentlyContinue)) {{ break }}\n\
                     Start-Sleep -Milliseconds 250\n\
                 }}\n\
                 if (Get-Process -Id $pidToWait -ErrorAction SilentlyContinue) {{\n\
                     Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue\n\
                     exit 1\n\
                 }}\n\
                 try {{\n\
                     Start-Process -FilePath '{installer}' -ArgumentList @({arg_list})\n\
                 }} finally {{\n\
                     Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue\n\
                 }}\n",
                installer = esc(path),
            );
            std::fs::write(&script_path, script)
                .map_err(|e| format!("Failed writing installer helper: {e}"))?;
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            std::process::Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-ExecutionPolicy",
                    "Bypass",
                    "-WindowStyle",
                    "Hidden",
                    "-File",
                ])
                .arg(&script_path)
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .map_err(|e| format!("Failed launching installer helper: {e}"))?;
            return Ok(InstallOutcome::Restarting);
        }
        if ext == "zip" {
            if let Ok(cur_exe) = std::env::current_exe()
                && let Some(exe_dir) = cur_exe.parent()
                && is_dir_writable(exe_dir)
            {
                let parent = path
                    .parent()
                    .ok_or_else(|| "Invalid update path".to_owned())?;
                let staging = parent.join("_staging");
                let _ = std::fs::remove_dir_all(&staging);
                let script_path = parent.join("_apply_update.ps1");
                let pid = std::process::id();
                let esc_ps = |s: &str| s.replace('\'', "''");
                let esc = |p: &std::path::Path| esc_ps(&crate::storage::display_path(p));
                let script = format!(
                    "\u{FEFF}$ErrorActionPreference = 'Stop'\n\
                     $pidToWait = {pid}\n\
                     for ($i = 0; $i -lt 120; $i++) {{\n\
                         if (-not (Get-Process -Id $pidToWait -ErrorAction SilentlyContinue)) {{ break }}\n\
                         Start-Sleep -Milliseconds 250\n\
                     }}\n\
                     if (Get-Process -Id $pidToWait -ErrorAction SilentlyContinue) {{\n\
                         Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue\n\
                         exit 1\n\
                     }}\n\
                     try {{\n\
                         Expand-Archive -LiteralPath '{zip}' -DestinationPath '{staging}' -Force\n\
                         $newExe = Get-ChildItem -LiteralPath '{staging}' -Recurse -Filter 'markverse.exe' | Select-Object -First 1\n\
                         if (-not $newExe) {{ exit 1 }}\n\
                         $target = '{target}'\n\
                         $backup = $target + '.old'\n\
                         if (Test-Path -LiteralPath $backup) {{ Remove-Item -LiteralPath $backup -Force -ErrorAction SilentlyContinue }}\n\
                         Move-Item -LiteralPath $target -Destination $backup -Force\n\
                         try {{\n\
                             Copy-Item -LiteralPath $newExe.FullName -Destination $target -Force\n\
                         }} catch {{\n\
                             Move-Item -LiteralPath $backup -Destination $target -Force\n\
                             exit 1\n\
                         }}\n\
                         Start-Process -FilePath $target\n\
                         Remove-Item -LiteralPath $backup -Force -ErrorAction SilentlyContinue\n\
                     }} finally {{\n\
                         Remove-Item -LiteralPath '{staging}' -Recurse -Force -ErrorAction SilentlyContinue\n\
                         Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue\n\
                     }}\n",
                    zip = esc(path),
                    staging = esc(&staging),
                    target = esc(&cur_exe),
                );
                std::fs::write(&script_path, script)
                    .map_err(|e| format!("Failed writing updater helper: {e}"))?;
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                std::process::Command::new("powershell")
                    .args([
                        "-NoProfile",
                        "-ExecutionPolicy",
                        "Bypass",
                        "-WindowStyle",
                        "Hidden",
                        "-File",
                    ])
                    .arg(&script_path)
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn()
                    .map_err(|e| format!("Failed launching updater helper: {e}"))?;
                return Ok(InstallOutcome::Restarting);
            }
            return Ok(InstallOutcome::HandedOff);
        }
        Ok(InstallOutcome::HandedOff)
    }

    #[cfg(target_os = "macos")]
    {
        if ext == "zip"
            && let Ok(cur_exe) = std::env::current_exe()
            && let Some(app_bundle) = cur_exe.ancestors().find(|a| {
                a.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("app"))
            })
            && let Some(app_parent) = app_bundle.parent()
            && is_dir_writable(app_parent)
        {
            let pid = std::process::id();
            // Stage inside `app_parent` so the final swap is an atomic same-FS rename.
            let staging = app_parent.join(format!(".markverse-update-staging-{pid}"));
            let _ = std::fs::remove_dir_all(&staging);
            std::fs::create_dir_all(&staging)
                .map_err(|e| format!("Failed creating staging dir: {e}"))?;
            let status = std::process::Command::new("ditto")
                .args(["-x", "-k"])
                .arg(path)
                .arg(&staging)
                .status()
                .map_err(|e| {
                    let _ = std::fs::remove_dir_all(&staging);
                    format!("Failed extracting update archive: {e}")
                })?;
            if !status.success() {
                let _ = std::fs::remove_dir_all(&staging);
                return Err("Failed extracting macOS update archive".into());
            }
            let new_app = staging.join("MarkVerse.app");
            if new_app.is_dir() {
                let sh_esc = |p: &std::path::Path| {
                    format!("'{}'", p.to_string_lossy().replace('\'', "'\\''"))
                };
                let app_name = app_bundle
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("MarkVerse.app");
                let bak = app_parent.join(format!(".{app_name}.old.{pid}"));
                let cmd = format!(
                    "i=0; while kill -0 {pid} 2>/dev/null && [ $i -lt 120 ]; do sleep 0.25; i=$((i+1)); done; \
                     if kill -0 {pid} 2>/dev/null; then rm -rf {staging}; exit 1; fi; \
                     rm -rf {bak}; \
                     if ! mv {app} {bak}; then rm -rf {staging}; exit 1; fi; \
                     if ! mv {new_app} {app}; then rm -rf {app}; mv {bak} {app}; rm -rf {staging}; exit 1; fi; \
                     rm -rf {bak} {staging}; open -n {app}",
                    app = sh_esc(app_bundle),
                    bak = sh_esc(&bak),
                    new_app = sh_esc(&new_app),
                    staging = sh_esc(&staging),
                );
                std::process::Command::new("/bin/sh")
                    .args(["-c", &cmd])
                    .spawn()
                    .map_err(|e| {
                        let _ = std::fs::remove_dir_all(&staging);
                        format!("Failed spawning macOS updater: {e}")
                    })?;
                return Ok(InstallOutcome::Restarting);
            }
            let _ = std::fs::remove_dir_all(&staging);
        }
        let _ = std::process::Command::new("open").arg(path).spawn();
        Ok(InstallOutcome::HandedOff)
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if ext == "gz"
            && let Ok(cur_exe) = std::env::current_exe()
            && let Some(exe_dir) = cur_exe.parent()
            && is_dir_writable(exe_dir)
        {
            let parent = path
                .parent()
                .ok_or_else(|| "Invalid update path".to_owned())?;
            let staging = parent.join("_staging");
            let _ = std::fs::remove_dir_all(&staging);
            std::fs::create_dir_all(&staging)
                .map_err(|e| format!("Failed creating staging dir: {e}"))?;
            let status = std::process::Command::new("tar")
                .arg("-xzf")
                .arg(path)
                .arg("-C")
                .arg(&staging)
                .status()
                .map_err(|e| {
                    let _ = std::fs::remove_dir_all(&staging);
                    format!("Failed extracting tar.gz: {e}")
                })?;
            if status.success() {
                let candidate = staging.join("MarkVerse-linux/markverse");
                if candidate.is_file() {
                    let pid = std::process::id();
                    let tmp_bin = exe_dir.join(format!(".markverse.new.{pid}"));
                    if let Err(e) = std::fs::copy(&candidate, &tmp_bin) {
                        let _ = std::fs::remove_file(&tmp_bin);
                        let _ = std::fs::remove_dir_all(&staging);
                        return Err(format!("Failed staging binary: {e}"));
                    }
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        let _ = std::fs::set_permissions(
                            &tmp_bin,
                            std::fs::Permissions::from_mode(0o755),
                        );
                    }
                    if let Err(e) = std::fs::rename(&tmp_bin, &cur_exe) {
                        let _ = std::fs::remove_file(&tmp_bin);
                        let _ = std::fs::remove_dir_all(&staging);
                        return Err(format!("Failed replacing binary: {e}"));
                    }
                    let _ = std::fs::remove_dir_all(&staging);
                    let sh_esc = |p: &std::path::Path| {
                        format!("'{}'", p.to_string_lossy().replace('\'', "'\\''"))
                    };
                    let cmd = format!(
                        "i=0; while kill -0 {pid} 2>/dev/null && [ $i -lt 120 ]; do sleep 0.25; i=$((i+1)); done; \
                         if kill -0 {pid} 2>/dev/null; then exit 1; fi; \
                         exec {exe}",
                        exe = sh_esc(&cur_exe),
                    );
                    std::process::Command::new("/bin/sh")
                        .args(["-c", &cmd])
                        .spawn()
                        .map_err(|e| format!("Failed relaunching updated binary: {e}"))?;
                    return Ok(InstallOutcome::Restarting);
                }
            }
            let _ = std::fs::remove_dir_all(&staging);
        }
        let _ = ext;
        Ok(InstallOutcome::HandedOff)
    }
}

/// Resolve the installation directory to pass to Inno Setup `/DIR=...` so
/// in-app updates always upgrade the currently running installation in-place
/// (e.g. a custom drive like `D:\Apps\MarkVerse`) instead of creating a second
/// copy in `%LOCALAPPDATA%\MarkVerse`. Skips Cargo `target/{debug,release}`
/// dev build outputs.
#[cfg(any(all(feature = "desktop", target_os = "windows"), test))]
fn windows_inno_target_dir(current_exe: &std::path::Path) -> Option<std::path::PathBuf> {
    let raw = current_exe.to_string_lossy();
    let stripped = crate::storage::display_path(std::path::Path::new(raw.as_ref()));
    let sep_idx = stripped.rfind(['\\', '/'])?;
    let dir = &stripped[..sep_idx];
    if dir.is_empty() {
        return None;
    }
    let segments: Vec<&str> = dir.split(['\\', '/']).filter(|s| !s.is_empty()).collect();
    if let Some(last) = segments.last()
        && (last.eq_ignore_ascii_case("debug") || last.eq_ignore_ascii_case("release"))
        && segments
            .iter()
            .rev()
            .skip(1)
            .take(2)
            .any(|s| s.eq_ignore_ascii_case("target"))
    {
        return None;
    }
    Some(std::path::PathBuf::from(dir))
}

#[cfg(feature = "desktop")]
fn is_dir_writable(dir: &std::path::Path) -> bool {
    let probe = dir.join(format!(".markverse-write-probe-{}", std::process::id()));
    if std::fs::File::create(&probe).is_ok() {
        let _ = std::fs::remove_file(&probe);
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_ordering_handles_prereleases() {
        let b1 = SemVer::parse("v0.1.0-beta.1").unwrap();
        let b2 = SemVer::parse("v0.1.0-beta.2").unwrap();
        let rc1 = SemVer::parse("v0.1.0-rc.1").unwrap();
        let stable = SemVer::parse("v0.1.0").unwrap();
        let next = SemVer::parse("0.2.0-beta.1").unwrap();
        assert!(b1 < b2);
        assert!(b2 < rc1);
        assert!(rc1 < stable);
        assert!(stable < next);
    }

    #[test]
    fn parses_github_and_cnb_release_payloads() {
        let gh = r###"[
            {
                "tag_name": "v0.2.0-beta.1",
                "name": "MarkVerse v0.2.0-beta.1",
                "body": "## Highlights\n- 2D LaTeX math",
                "prerelease": true,
                "draft": false,
                "published_at": "2026-12-07T10:00:00Z",
                "html_url": "https://github.com/markverse-app/markverse/releases/tag/v0.2.0-beta.1",
                "assets": [
                    {
                        "name": "MarkVerse-v0.2.0-beta.1-windows-x64-setup.exe",
                        "browser_download_url": "https://github.com/markverse-app/markverse/releases/download/v0.2.0-beta.1/MarkVerse-v0.2.0-beta.1-windows-x64-setup.exe",
                        "size": 12345678
                    },
                    {
                        "name": "SHA256SUMS.txt",
                        "browser_download_url": "https://github.com/markverse-app/markverse/releases/download/v0.2.0-beta.1/SHA256SUMS.txt",
                        "size": 256
                    }
                ]
            },
            {
                "tag_name": "v0.3.0",
                "draft": true,
                "assets": []
            }
        ]"###;
        let parsed = parse_releases_json(UpdateSource::GitHub, gh).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].short_date(), "2026-12-07");
        assert!(parsed[0].prerelease);
        let win = select_platform_asset(&parsed[0].assets, "windows", "x86_64").unwrap();
        assert!(win.name.ends_with("-setup.exe"));

        let cnb = r###"{
            "releases": [
                {
                    "tag_ref": "refs/tags/v0.2.0",
                    "title": "MarkVerse v0.2.0",
                    "body": "CNB release notes",
                    "is_prerelease": false,
                    "is_draft": false,
                    "published_at": "2026-12-08T08:00:00Z",
                    "assets": [
                        {
                            "name": "MarkVerse-v0.2.0-macos-arm64.dmg",
                            "path": "/xddcode/markverse/-/releases/download/v0.2.0/MarkVerse-v0.2.0-macos-arm64.dmg",
                            "size_in_byte": 9876543
                        }
                    ]
                }
            ]
        }"###;
        let parsed_cnb = parse_releases_json(UpdateSource::Cnb, cnb).unwrap();
        assert_eq!(parsed_cnb.len(), 1);
        assert_eq!(
            parsed_cnb[0].assets[0].download_url,
            "https://cnb.cool/xddcode/markverse/-/releases/download/v0.2.0/MarkVerse-v0.2.0-macos-arm64.dmg"
        );
        assert_eq!(
            parsed_cnb[0].html_url,
            "https://cnb.cool/xddcode/markverse/-/releases/tag/v0.2.0"
        );
    }

    #[test]
    fn sha256sums_lookup_matches_case_insensitively() {
        let sums = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  MarkVerse-v0.1.0-windows-x64-setup.exe\n";
        assert_eq!(
            lookup_sha256sum(sums, "markverse-v0.1.0-windows-x64-setup.exe").as_deref(),
            Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
        );
    }

    #[test]
    fn parses_github_atom_feed_and_expanded_assets_fallback() {
        let xml = r###"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <entry>
    <id>tag:github.com,2008:Repository/1454989855/v0.2.0-beta.1</id>
    <updated>2026-12-07T11:01:29Z</updated>
    <link rel="alternate" type="text/html" href="https://github.com/markverse-app/markverse/releases/tag/v0.2.0-beta.1"/>
    <title>MarkVerse v0.2.0-beta.1</title>
    <content type="html">&lt;p&gt;Highlights&lt;/p&gt;&lt;ul&gt;&lt;li&gt;Dual-source updater&lt;/li&gt;&lt;/ul&gt;</content>
  </entry>
</feed>"###;
        let parsed = parse_github_releases_atom(xml).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].tag_name, "v0.2.0-beta.1");
        assert_eq!(parsed[0].name, "MarkVerse v0.2.0-beta.1");
        assert!(parsed[0].prerelease);
        assert_eq!(parsed[0].short_date(), "2026-12-07");
        assert!(parsed[0].body.contains("Highlights"));
        assert!(parsed[0].body.contains("- Dual-source updater"));

        let html = r###"<a href="/markverse-app/markverse/releases/download/v0.2.0-beta.1/MarkVerse-v0.2.0-beta.1-windows-x64-setup.exe">setup</a>
        <a href="/markverse-app/markverse/releases/download/v0.2.0-beta.1/SHA256SUMS.txt">sums</a>
        <a href="/markverse-app/markverse/archive/refs/tags/v0.2.0-beta.1.zip">src</a>"###;
        let assets = parse_github_expanded_assets(html);
        assert_eq!(assets.len(), 2);
        assert_eq!(
            assets[0].download_url,
            "https://github.com/markverse-app/markverse/releases/download/v0.2.0-beta.1/MarkVerse-v0.2.0-beta.1-windows-x64-setup.exe"
        );
        assert_eq!(assets[1].name, "SHA256SUMS.txt");
    }

    #[test]
    fn update_url_allowlist_and_tag_sanitization_block_untrusted_inputs() {
        assert!(is_allowed_update_url(
            "https://github.com/markverse-app/markverse/releases/download/v0.1.0/app.exe"
        ));
        assert!(is_allowed_update_url(
            "https://objects.githubusercontent.com/github-production-release-asset/123"
        ));
        assert!(is_allowed_update_url(
            "https://cnb.cool/xddcode/markverse/-/releases/download/v0.1.0/app.exe"
        ));
        assert!(!is_allowed_update_url("http://github.com/a/b"));
        assert!(!is_allowed_update_url("https://evil.example.com/app.exe"));
        assert!(!is_allowed_update_url(
            "https://github.com@evil.example.com/app.exe"
        ));
        assert!(!is_allowed_update_url("https://notgithub.com/app.exe"));
        assert!(!is_allowed_update_url(
            "https://github.com/other/repo/releases/download/v0.1.0/app.exe"
        ));
        assert!(!is_allowed_update_url(
            "https://cnb.cool/other/repo/-/releases/download/v0.1.0/app.exe"
        ));
        assert!(!is_allowed_update_url(
            "https://github.com\\@evil.example.com/markverse-app/markverse/releases/download/v0.1.0/app.exe"
        ));

        assert_eq!(
            sanitize_tag_for_dir("v0.1.0-beta.2").unwrap(),
            "v0.1.0-beta.2"
        );
        assert!(sanitize_tag_for_dir("").is_err());
        assert!(sanitize_tag_for_dir(".").is_err());
        assert!(sanitize_tag_for_dir("..").is_err());
        assert!(sanitize_tag_for_dir("v1..2").is_err());
    }

    #[test]
    fn short_date_and_platform_asset_selection_handle_edge_cases() {
        let make = |name: &str| ReleaseAsset {
            name: name.to_owned(),
            download_url: format!(
                "https://github.com/markverse-app/markverse/releases/download/v0.2.0/{name}"
            ),
            size: 100,
        };
        let arm_only = vec![
            make("MarkVerse-v0.2.0-macos-arm64.zip"),
            make("MarkVerse-v0.2.0-linux-x64.tar.gz"),
        ];
        // Intel macOS must never fall back to arm64; Windows must never pick macOS zip;
        // Linux aarch64 must never pick linux-x64.
        assert!(select_platform_asset(&arm_only, "macos", "x86_64").is_none());
        assert!(select_platform_asset(&arm_only, "windows", "x86_64").is_none());
        assert!(select_platform_asset(&arm_only, "linux", "aarch64").is_none());
        assert_eq!(
            select_platform_asset(&arm_only, "linux", "x86_64")
                .unwrap()
                .name,
            "MarkVerse-v0.2.0-linux-x64.tar.gz"
        );

        let linux_arm = vec![make("MarkVerse-v0.2.0-linux-arm64.tar.gz")];
        assert_eq!(
            select_platform_asset(&linux_arm, "linux", "aarch64")
                .unwrap()
                .name,
            "MarkVerse-v0.2.0-linux-arm64.tar.gz"
        );

        let cjk_date = ReleaseInfo {
            tag_name: "v0.2.0".into(),
            name: "v0.2.0".into(),
            body: String::new(),
            prerelease: false,
            published_at: "2026年12月08日额外".into(),
            html_url: String::new(),
            assets: Vec::new(),
        };
        assert_eq!(cjk_date.short_date(), "2026年12月08");

        let untrusted_atom = r###"<feed><entry>
            <id>tag:github.com,2008:Repository/1/v0.2.0</id>
            <updated>2026-12-08T00:00:00Z</updated>
            <link rel="alternate" href="https://evil.example.com/releases/tag/v0.2.0"/>
            <title>v0.2.0</title>
        </entry></feed>"###;
        let parsed = parse_github_releases_atom(untrusted_atom).unwrap();
        assert_eq!(
            parsed[0].html_url,
            "https://github.com/markverse-app/markverse/releases/tag/v0.2.0"
        );

        let evil_cnb = r###"{
            "releases": [{
                "tag_ref": "refs/tags/v0.2.0",
                "assets": [
                    { "name": "evil1.dmg", "path": "//evil.example.com/app.dmg" },
                    { "name": "evil2.dmg", "path": "/other/repo/-/releases/download/v0.2.0/app.dmg" }
                ]
            }]
        }"###;
        let parsed_cnb = parse_releases_json(UpdateSource::Cnb, evil_cnb).unwrap();
        assert!(parsed_cnb[0].assets.is_empty());
    }

    #[test]
    fn windows_inno_target_dir_tracks_custom_install_and_skips_cargo_target() {
        assert_eq!(
            windows_inno_target_dir(std::path::Path::new(
                r"D:\insentek\develop\MarkVerse\markverse.exe"
            )),
            Some(std::path::PathBuf::from(r"D:\insentek\develop\MarkVerse"))
        );
        assert_eq!(
            windows_inno_target_dir(std::path::Path::new(
                r"\\?\D:\Program Files\MarkVerse\markverse.exe"
            )),
            Some(std::path::PathBuf::from(r"D:\Program Files\MarkVerse"))
        );
        assert_eq!(
            windows_inno_target_dir(std::path::Path::new(
                r"D:\repo\markverse\target\release\markverse.exe"
            )),
            None
        );
        assert_eq!(
            windows_inno_target_dir(std::path::Path::new(
                r"D:\repo\markverse\target\x86_64-pc-windows-msvc\debug\markverse.exe"
            )),
            None
        );
    }
}
