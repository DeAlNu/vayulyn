//! Remote resource capability metadata discovered before downloading.
//!
//! Captures final resolved URLs, sanitized filenames, byte-range capabilities,
//! and resume validators (`ETag`, `Last-Modified`) prior to spawning workers.

use crate::sanitizer::sanitize_filename;

/// Metadata learned by probing a remote URL before spawning download workers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeMetadata {
    /// Final resolved URL after following any HTTP 3xx redirects.
    pub final_url: String,
    /// Suggested safe filename derived from `Content-Disposition` or the URL path.
    pub filename: String,
    /// Total content length in bytes, if advertised by the server.
    pub content_length: Option<u64>,
    /// Whether the server advertises `Accept-Ranges: bytes`.
    pub supports_range: bool,
    /// Optional `ETag` validator used to verify file consistency on resume.
    pub etag: Option<String>,
    /// Optional `Content-Type` header value.
    pub content_type: Option<String>,
}

impl ProbeMetadata {
    /// Derives a sanitized filename from a URL path when `Content-Disposition` is absent.
    #[must_use]
    pub fn filename_from_url(url: &str) -> String {
        let without_fragment = url.split('#').next().unwrap_or(url);
        let without_query = without_fragment
            .split('?')
            .next()
            .unwrap_or(without_fragment);

        let candidate = without_query.rsplit('/').next().unwrap_or("");
        sanitize_filename(candidate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_filename_from_signed_url() {
        let url = "https://cdn.example.com/releases/vayulyn-0.1.0.msi?token=abc123#top";
        assert_eq!(ProbeMetadata::filename_from_url(url), "vayulyn-0.1.0.msi");
    }
}
