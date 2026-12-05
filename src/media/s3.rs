//! Pure-Rust S3-compatible object storage backend with AWS Signature V4.
//!
//! Uses a static preset registry ([`S3_PRESETS`]) so adding new S3-compatible
//! cloud providers (Cloudflare R2, Aliyun OSS, Tencent COS, AWS S3, MinIO, etc.)
//! requires only adding one declarative entry.

use super::{
    ImagePayload, MediaStore, ProbeResult, StoreContext, StoredImage, expand_path_prefix,
    generate_filename,
};
use crate::preferences::{ImageNamingRule, S3Config, S3PresetId};
#[cfg(feature = "desktop")]
use chrono::Utc;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

type HmacSha256 = Hmac<Sha256>;

/// Declarative provider preset metadata for Settings quick-fill & hints.
#[derive(Clone, Copy, Debug)]
pub struct S3Preset {
    pub id: S3PresetId,
    pub label_zh: &'static str,
    pub label_en: &'static str,
    pub default_region: &'static str,
    pub default_path_style: bool,
    pub endpoint_hint: &'static str,
    pub domain_hint: &'static str,
}

pub const S3_PRESETS: &[S3Preset] = &[
    S3Preset {
        id: S3PresetId::CloudflareR2,
        label_zh: "Cloudflare R2",
        label_en: "Cloudflare R2",
        default_region: "auto",
        default_path_style: true,
        endpoint_hint: "https://<account_id>.r2.cloudflarestorage.com",
        domain_hint: "https://img.example.com（建议填写 R2 公开自定义域名）",
    },
    S3Preset {
        id: S3PresetId::AliyunOss,
        label_zh: "阿里云 OSS",
        label_en: "Aliyun OSS",
        default_region: "cn-hangzhou",
        default_path_style: false,
        endpoint_hint: "https://oss-cn-hangzhou.aliyuncs.com",
        domain_hint: "可选自定义 CDN 域名（留空则使用默认 Bucket 域名）",
    },
    S3Preset {
        id: S3PresetId::TencentCos,
        label_zh: "腾讯云 COS",
        label_en: "Tencent COS",
        default_region: "ap-guangzhou",
        default_path_style: false,
        endpoint_hint: "https://cos.ap-guangzhou.myqcloud.com",
        domain_hint: "可选自定义 CDN 域名",
    },
    S3Preset {
        id: S3PresetId::AwsS3,
        label_zh: "AWS S3",
        label_en: "AWS S3",
        default_region: "us-east-1",
        default_path_style: false,
        endpoint_hint: "https://s3.us-east-1.amazonaws.com",
        domain_hint: "可选 CloudFront 公开域名",
    },
    S3Preset {
        id: S3PresetId::MinioCustom,
        label_zh: "MinIO / 自定义",
        label_en: "MinIO / Custom",
        default_region: "us-east-1",
        default_path_style: true,
        endpoint_hint: "https://s3.example.com 或 http://127.0.0.1:9000",
        domain_hint: "可选公开访问域名",
    },
];

pub fn s3_preset(id: S3PresetId) -> &'static S3Preset {
    S3_PRESETS
        .iter()
        .find(|p| p.id == id)
        .unwrap_or(&S3_PRESETS[0])
}

/// Pure-Rust S3-compatible object storage backend implementing [`MediaStore`].
pub struct S3MediaStore {
    config: S3Config,
    secret_access_key: String,
    naming: ImageNamingRule,
}

impl S3MediaStore {
    pub fn new(config: S3Config, secret_access_key: String, naming: ImageNamingRule) -> Self {
        Self {
            config,
            secret_access_key,
            naming,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.config.endpoint.trim().is_empty() {
            return Err("请先在设置中填写 S3 Endpoint 地址".into());
        }
        if self.config.bucket.trim().is_empty() {
            return Err("请先在设置中填写 S3 Bucket 名称".into());
        }
        if self.config.access_key_id.trim().is_empty() {
            return Err("请先在设置中填写 Access Key ID".into());
        }
        if self.secret_access_key.trim().is_empty() {
            return Err("请先在设置中填写 Secret Access Key".into());
        }
        let ep = self.config.endpoint.trim();
        if !ep.starts_with("https://") && !ep.starts_with("http://") {
            return Err("S3 Endpoint 必须以 https:// 或 http:// 开头".into());
        }
        Ok(())
    }

    /// Build the `(request_url, host_header, canonical_uri)` triple for an object key
    /// (or empty key for bucket-level `HEAD` probe).
    pub fn resolve_request_target(
        &self,
        object_key: &str,
    ) -> Result<(String, String, String), String> {
        let ep = self.config.endpoint.trim().trim_end_matches('/');
        let (scheme, rest) = ep
            .split_once("://")
            .ok_or_else(|| "S3 Endpoint 缺少协议头（https:// 或 http://）".to_owned())?;
        let host_part = rest.split('/').next().unwrap_or(rest).trim();
        if host_part.is_empty() {
            return Err("S3 Endpoint 主机名无效".into());
        }
        let bucket = self.config.bucket.trim().trim_matches('/');
        let key_clean = object_key.trim_start_matches('/');

        if self.config.force_path_style {
            let canonical_uri = if key_clean.is_empty() {
                format!("/{}", uri_encode_path(bucket))
            } else {
                format!(
                    "/{}/{}",
                    uri_encode_path(bucket),
                    uri_encode_path(key_clean)
                )
            };
            let url = format!("{scheme}://{host_part}{canonical_uri}");
            Ok((url, host_part.to_owned(), canonical_uri))
        } else {
            let vhost = format!("{bucket}.{host_part}");
            let canonical_uri = if key_clean.is_empty() {
                "/".to_owned()
            } else {
                format!("/{}", uri_encode_path(key_clean))
            };
            let url = format!("{scheme}://{vhost}{canonical_uri}");
            Ok((url, vhost, canonical_uri))
        }
    }

    /// Build the final public Markdown URL written into the document after upload.
    pub fn build_public_url(&self, object_key: &str) -> Result<String, String> {
        let key_clean = object_key.trim_start_matches('/');
        let encoded_key = uri_encode_path(key_clean);
        let domain = self.config.public_domain.trim().trim_end_matches('/');
        if !domain.is_empty() {
            let prefix = if domain.starts_with("https://") || domain.starts_with("http://") {
                domain.to_owned()
            } else {
                format!("https://{domain}")
            };
            return Ok(format!("{prefix}/{encoded_key}"));
        }
        let (url, _, _) = self.resolve_request_target(key_clean)?;
        Ok(url)
    }

    #[cfg(feature = "desktop")]
    fn effective_region(&self) -> &str {
        let r = self.config.region.trim();
        if r.is_empty() {
            s3_preset(self.config.preset).default_region
        } else {
            r
        }
    }
}

/// Signed headers produced by AWS Signature Version 4.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SigV4Headers {
    pub amz_date: String,
    pub payload_sha256: String,
    pub authorization: String,
}

/// Parameters for computing an AWS Signature Version 4 header set.
#[derive(Clone, Copy, Debug)]
pub struct SigV4Request<'a> {
    pub method: &'a str,
    pub canonical_uri: &'a str,
    pub host: &'a str,
    pub region: &'a str,
    pub access_key_id: &'a str,
    pub secret_access_key: &'a str,
    pub payload: &'a [u8],
    pub amz_date: &'a str,
}

/// Compute AWS Signature Version 4 headers for an S3 request.
pub fn sign_s3_v4(req: &SigV4Request<'_>) -> SigV4Headers {
    let date_stamp = &req.amz_date[..8.min(req.amz_date.len())];
    let payload_sha256 = sha256_hex(req.payload);

    let canonical_headers = format!(
        "host:{}\nx-amz-content-sha256:{payload_sha256}\nx-amz-date:{}\n",
        req.host, req.amz_date
    );
    let signed_headers = "host;x-amz-content-sha256;x-amz-date";
    let canonical_request = format!(
        "{}\n{}\n\n{canonical_headers}\n{signed_headers}\n{payload_sha256}",
        req.method, req.canonical_uri
    );

    let credential_scope = format!("{date_stamp}/{}/s3/aws4_request", req.region);
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{}\n{credential_scope}\n{}",
        req.amz_date,
        sha256_hex(canonical_request.as_bytes())
    );

    let k_date = hmac_sha256(
        format!("AWS4{}", req.secret_access_key).as_bytes(),
        date_stamp.as_bytes(),
    );
    let k_region = hmac_sha256(&k_date, req.region.as_bytes());
    let k_service = hmac_sha256(&k_region, b"s3");
    let k_signing = hmac_sha256(&k_service, b"aws4_request");
    let signature = hex::encode(hmac_sha256(&k_signing, string_to_sign.as_bytes()));

    let authorization = format!(
        "AWS4-HMAC-SHA256 Credential={}/{credential_scope}, SignedHeaders={signed_headers}, Signature={signature}",
        req.access_key_id
    );
    SigV4Headers {
        amz_date: req.amz_date.to_owned(),
        payload_sha256,
        authorization,
    }
}

fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

/// RFC 3986 percent-encoding for S3 URI paths, preserving `/` separators.
pub fn uri_encode_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(byte as char);
            }
            b => {
                out.push('%');
                out.push_str(&format!("{b:02X}"));
            }
        }
    }
    out
}

impl MediaStore for S3MediaStore {
    fn kind(&self) -> &'static str {
        s3_preset(self.config.preset).label_zh
    }

    fn put(&self, payload: &ImagePayload, ctx: &StoreContext) -> Result<StoredImage, String> {
        self.validate()?;
        let prefix = expand_path_prefix(&self.config.path_prefix);
        let doc_stem = ctx
            .doc_path
            .as_ref()
            .and_then(|p| p.file_stem())
            .and_then(|s| s.to_str());
        let filename = generate_filename(payload, self.naming, doc_stem);
        let object_key = format!("{prefix}{filename}");

        #[cfg(feature = "desktop")]
        {
            let (url, host, canonical_uri) = self.resolve_request_target(&object_key)?;
            let amz_date = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
            let sig = sign_s3_v4(&SigV4Request {
                method: "PUT",
                canonical_uri: &canonical_uri,
                host: &host,
                region: self.effective_region(),
                access_key_id: self.config.access_key_id.trim(),
                secret_access_key: self.secret_access_key.trim(),
                payload: &payload.bytes,
                amz_date: &amz_date,
            });
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .timeout_global(Some(std::time::Duration::from_secs(45)))
                .http_status_as_error(false)
                .build()
                .into();
            let resp = agent
                .put(&url)
                .header("Host", &host)
                .header("Content-Type", payload.format.mime_type())
                .header("x-amz-date", &sig.amz_date)
                .header("x-amz-content-sha256", &sig.payload_sha256)
                .header("Authorization", &sig.authorization)
                .send(&payload.bytes)
                .map_err(format_ureq_error)?;

            let status = resp.status().as_u16();
            if !(200..300).contains(&status) {
                return Err(format_s3_status_error(status));
            }
            let markdown_url = self.build_public_url(&object_key)?;
            Ok(StoredImage {
                markdown_url,
                alt: payload.alt.clone(),
                local_preview_path: None,
                backend_label: self.kind(),
                fell_back_to_local: false,
                warning: None,
            })
        }

        #[cfg(not(feature = "desktop"))]
        {
            let _ = object_key;
            Err("当前构建未启用网络上传能力（需 desktop 特性）".into())
        }
    }

    fn probe(&self) -> Result<ProbeResult, String> {
        self.validate()?;

        #[cfg(feature = "desktop")]
        {
            let started = std::time::Instant::now();
            let (url, host, canonical_uri) = self.resolve_request_target("")?;
            let amz_date = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
            let sig = sign_s3_v4(&SigV4Request {
                method: "HEAD",
                canonical_uri: &canonical_uri,
                host: &host,
                region: self.effective_region(),
                access_key_id: self.config.access_key_id.trim(),
                secret_access_key: self.secret_access_key.trim(),
                payload: b"",
                amz_date: &amz_date,
            });
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .timeout_global(Some(std::time::Duration::from_secs(15)))
                .http_status_as_error(false)
                .build()
                .into();
            let resp = agent
                .head(&url)
                .header("Host", &host)
                .header("x-amz-date", &sig.amz_date)
                .header("x-amz-content-sha256", &sig.payload_sha256)
                .header("Authorization", &sig.authorization)
                .call()
                .map_err(format_ureq_error)?;

            let latency_ms = started.elapsed().as_millis() as u64;
            let status = resp.status().as_u16();
            if (200..300).contains(&status) {
                Ok(ProbeResult {
                    ok: true,
                    message: format!("连接成功（{} · {latency_ms} ms）", self.kind()),
                    latency_ms,
                })
            } else {
                Err(format_s3_status_error(status))
            }
        }

        #[cfg(not(feature = "desktop"))]
        {
            Err("当前构建未启用网络测试能力（需 desktop 特性）".into())
        }
    }
}

#[cfg(feature = "desktop")]
fn format_ureq_error(err: ureq::Error) -> String {
    let msg = err.to_string();
    if msg.contains("dns") || msg.contains("lookup") {
        format!("无法解析 S3 Endpoint 域名，请检查网络或地址：{msg}")
    } else if msg.contains("timeout") || msg.contains("timed out") {
        "连接 S3 超时，请检查 Endpoint 与代理设置".into()
    } else {
        format!("S3 网络请求失败：{msg}")
    }
}

#[cfg(feature = "desktop")]
fn format_s3_status_error(status: u16) -> String {
    match status {
        401 | 403 => {
            format!("S3 鉴权失败（HTTP {status}），请检查 Access Key、Secret Key、Region 或桶权限")
        }
        404 => {
            "找不到目标 Bucket（HTTP 404），请检查 Bucket 名称、Endpoint 或 Path-Style 开关".into()
        }
        301 | 307 => {
            format!("Endpoint 区域不匹配（HTTP {status}），请确认 Region 与 Endpoint 对应")
        }
        _ => format!("S3 服务返回异常状态（HTTP {status}）"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_path_style_virtual_host_and_custom_domain_urls() {
        let r2 = S3MediaStore::new(
            S3Config {
                preset: S3PresetId::CloudflareR2,
                endpoint: "https://abc123.r2.cloudflarestorage.com".into(),
                region: "auto".into(),
                bucket: "notes".into(),
                path_prefix: "img/".into(),
                public_domain: "https://img.markverse.app".into(),
                access_key_id: "ak".into(),
                force_path_style: true,
                fallback_to_local: true,
            },
            "sk".into(),
            ImageNamingRule::DateHash,
        );
        let (url, host, uri) = r2.resolve_request_target("img/a.png").unwrap();
        assert_eq!(
            url,
            "https://abc123.r2.cloudflarestorage.com/notes/img/a.png"
        );
        assert_eq!(host, "abc123.r2.cloudflarestorage.com");
        assert_eq!(uri, "/notes/img/a.png");
        assert_eq!(
            r2.build_public_url("img/a.png").unwrap(),
            "https://img.markverse.app/img/a.png"
        );

        let oss = S3MediaStore::new(
            S3Config {
                preset: S3PresetId::AliyunOss,
                endpoint: "https://oss-cn-hangzhou.aliyuncs.com".into(),
                region: "cn-hangzhou".into(),
                bucket: "my-bucket".into(),
                path_prefix: String::new(),
                public_domain: String::new(),
                access_key_id: "ak".into(),
                force_path_style: false,
                fallback_to_local: true,
            },
            "sk".into(),
            ImageNamingRule::DateHash,
        );
        let (url, host, uri) = oss.resolve_request_target("dir/pic 1.png").unwrap();
        assert_eq!(
            url,
            "https://my-bucket.oss-cn-hangzhou.aliyuncs.com/dir/pic%201.png"
        );
        assert_eq!(host, "my-bucket.oss-cn-hangzhou.aliyuncs.com");
        assert_eq!(uri, "/dir/pic%201.png");
    }

    #[test]
    fn sigv4_signature_is_deterministic_and_well_formed() {
        let sig = sign_s3_v4(&SigV4Request {
            method: "PUT",
            canonical_uri: "/notes/test.png",
            host: "example.r2.cloudflarestorage.com",
            region: "auto",
            access_key_id: "AKIAEXAMPLE",
            secret_access_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            payload: b"hello-world",
            amz_date: "20261205T030000Z",
        });
        assert_eq!(sig.amz_date, "20261205T030000Z");
        assert!(sig.authorization.starts_with(
            "AWS4-HMAC-SHA256 Credential=AKIAEXAMPLE/20261205/auto/s3/aws4_request, SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature="
        ));
        let sig_hex = sig.authorization.rsplit("Signature=").next().unwrap();
        assert_eq!(sig_hex.len(), 64);
    }
}
