//! Configuration and request models for Vayulyn downloads.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use url::Url;

use crate::error::{Result, VayulynError};
use crate::segment::DEFAULT_MIN_SPLIT_BYTES;

/// Validates an optional proxy URL (`http://`, `https://`, `socks5://`, or `socks5h://`).
pub fn validate_proxy_url(raw: &str) -> Result<()> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let parsed = Url::parse(trimmed).map_err(|e| VayulynError::InvalidUrl {
        url: trimmed.to_string(),
        reason: format!("invalid proxy URL: {e}"),
    })?;
    let scheme = parsed.scheme();
    if !matches!(scheme, "http" | "https" | "socks5" | "socks5h") {
        return Err(VayulynError::InvalidUrl {
            url: trimmed.to_string(),
            reason: format!(
                "unsupported proxy scheme '{scheme}' (expected http, https, socks5, or socks5h)"
            ),
        });
    }
    if parsed.host_str().is_none() {
        return Err(VayulynError::InvalidUrl {
            url: trimmed.to_string(),
            reason: "proxy URL is missing a hostname".to_string(),
        });
    }
    Ok(())
}

/// Supported cryptographic checksum algorithms for post-download verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChecksumAlgorithm {
    Sha256,
    Blake3,
}

impl std::fmt::Display for ChecksumAlgorithm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Sha256 => write!(f, "sha256"),
            Self::Blake3 => write!(f, "blake3"),
        }
    }
}

/// Behavior when a target destination file already exists on disk.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DuplicatePolicy {
    /// Keep both files by appending ` (1)`, ` (2)`, etc.
    #[default]
    Rename,
    /// Skip downloading if a matching file already exists at the destination.
    Skip,
    /// Replace the existing destination file upon completion.
    Overwrite,
}

/// Expected file integrity digest supplied by the caller or mirror metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpectedChecksum {
    pub algorithm: ChecksumAlgorithm,
    /// Lowercase or uppercase hexadecimal digest string.
    pub hex_digest: String,
}

/// Global engine configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineConfig {
    /// Default directory where completed downloads are saved.
    pub default_download_dir: PathBuf,
    /// Path to the SQLite WAL database file.
    pub database_path: PathBuf,
    /// Maximum concurrent downloads running at the same time in the queue.
    pub max_concurrent_downloads: usize,
    /// Default maximum parallel connections per individual download.
    pub default_max_connections: usize,
    /// Minimum remaining segment size required before dynamic bisection splits it.
    pub min_split_bytes: u64,
    /// Optional global speed limit in bytes per second (`None` = unlimited).
    pub global_speed_limit_bps: Option<u64>,
    /// Maximum automatic retry attempts per segment on transient network failures.
    pub max_retries_per_segment: u32,
    /// Custom User-Agent header sent on HTTP requests.
    pub user_agent: String,
    /// Connect timeout in seconds.
    pub connect_timeout_secs: u64,
    /// Read idle timeout in seconds per stream chunk.
    pub read_timeout_secs: u64,
    /// Whether to honor system/environment HTTP(S) proxy settings (`true` by default).
    pub use_system_proxy: bool,
    /// Optional explicit proxy URL (`http://...`, `https://...`, or `socks5://...`).
    pub proxy_url: Option<String>,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            default_download_dir: PathBuf::from("downloads"),
            database_path: PathBuf::from("vayulyn.db"),
            max_concurrent_downloads: 3,
            default_max_connections: 8,
            min_split_bytes: DEFAULT_MIN_SPLIT_BYTES,
            global_speed_limit_bps: None,
            max_retries_per_segment: 6,
            user_agent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36".to_string(),
            connect_timeout_secs: 20,
            read_timeout_secs: 30,
            use_system_proxy: true,
            proxy_url: None,
        }
    }
}

/// Parameters for adding a new download task.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadRequest {
    /// Target HTTP/HTTPS download URL.
    pub url: String,
    /// Optional target directory (falls back to `EngineConfig::default_download_dir`).
    pub save_dir: Option<PathBuf>,
    /// Optional explicit output filename (sanitized automatically).
    pub filename: Option<String>,
    /// Optional origin web page URL saved for One-Click Smart Link Refresh on `403`/`410`.
    pub referrer_page_url: Option<String>,
    /// Optional extra HTTP headers (e.g., `Cookie`, `Referer`, `Authorization`).
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// Optional per-download max parallel connections (defaults to engine setting).
    pub max_connections: Option<usize>,
    /// Optional per-download speed limit in bytes per second.
    pub speed_limit_bps: Option<u64>,
    /// Optional expected cryptographic checksum to verify on completion.
    pub expected_checksum: Option<ExpectedChecksum>,
}

impl DownloadRequest {
    /// Creates a minimal download request for a URL using engine defaults.
    #[must_use]
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            save_dir: None,
            filename: None,
            referrer_page_url: None,
            headers: BTreeMap::new(),
            max_connections: None,
            speed_limit_bps: None,
            expected_checksum: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_proxy_urls_strictly() {
        assert!(validate_proxy_url("").is_ok());
        assert!(validate_proxy_url("   ").is_ok());
        assert!(validate_proxy_url("http://127.0.0.1:8080").is_ok());
        assert!(validate_proxy_url("https://proxy.example.com:8443").is_ok());
        assert!(validate_proxy_url("socks5://127.0.0.1:1080").is_ok());
        assert!(validate_proxy_url("socks5h://user:pass@127.0.0.1:1080").is_ok());

        assert!(validate_proxy_url("ftp://127.0.0.1:21").is_err());
        assert!(validate_proxy_url("not-a-url").is_err());
        assert!(validate_proxy_url("socks5://").is_err());
    }
}
