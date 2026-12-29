//! Remote resource capability probing (`HEAD` + partial `GET Range: bytes=0-0`).
//!
//! Discovers final resolved URLs after redirects, sanitized filenames from
//! `Content-Disposition` (including RFC 5987 UTF-8 filenames) or URL paths,
//! content length, byte-range support, and `ETag`/`Last-Modified` validators.

use std::collections::BTreeMap;

use reqwest::header::{
    HeaderMap, HeaderName, HeaderValue, ACCEPT_RANGES, CONTENT_DISPOSITION, CONTENT_LENGTH,
    CONTENT_RANGE, CONTENT_TYPE, ETAG, LAST_MODIFIED, RANGE,
};
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::error::{Result, VayulynError};
use crate::sanitizer::sanitize_filename;

/// Metadata learned by probing a remote URL before spawning download workers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbeMetadata {
    /// Final resolved URL after following any HTTP 3xx redirects.
    pub final_url: String,
    /// Suggested safe filename derived from `Content-Disposition` or the URL path.
    pub filename: String,
    /// Total content length in bytes, if advertised by the server.
    pub content_length: Option<u64>,
    /// Whether the server supports HTTP byte-range requests (`Accept-Ranges: bytes` or `206`).
    pub supports_range: bool,
    /// Optional `ETag` validator used to verify file consistency on resume.
    pub etag: Option<String>,
    /// Optional `Last-Modified` validator used as fallback consistency check.
    pub last_modified: Option<String>,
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
        let decoded = percent_decode_utf8(candidate);
        sanitize_filename(&decoded)
    }

    /// Returns the best available server validator (`ETag` preferred over `Last-Modified`).
    #[must_use]
    pub fn validator(&self) -> Option<&str> {
        self.etag.as_deref().or(self.last_modified.as_deref())
    }
}

/// Validates and parses an HTTP(S) URL string.
pub fn validate_http_url(raw: &str) -> Result<Url> {
    let parsed = Url::parse(raw).map_err(|err| VayulynError::InvalidUrl {
        url: raw.to_string(),
        reason: err.to_string(),
    })?;

    match parsed.scheme() {
        "http" | "https" => Ok(parsed),
        other => Err(VayulynError::InvalidUrl {
            url: raw.to_string(),
            reason: format!("unsupported scheme '{other}' (expected http or https)"),
        }),
    }
}

/// Converts a map of caller-provided HTTP headers into a `reqwest::header::HeaderMap`.
#[must_use]
pub fn build_header_map(headers: &BTreeMap<String, String>) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (k, v) in headers {
        if let (Ok(name), Ok(val)) = (
            HeaderName::from_bytes(k.as_bytes()),
            HeaderValue::from_str(v),
        ) {
            map.insert(name, val);
        }
    }
    map
}

/// Probes a remote HTTP(S) URL to determine size, range support, filename, and validators.
///
/// Strategy:
/// 1. Send `HEAD` first (zero body transfer).
/// 2. If `HEAD` is rejected (`405`/`501`/`403`) or omits `Content-Length`/`Accept-Ranges`,
///    fall back to a 1-byte partial `GET` (`Range: bytes=0-0`) to inspect `Content-Range`.
pub async fn probe_url(
    client: &Client,
    raw_url: &str,
    extra_headers: &BTreeMap<String, String>,
) -> Result<ProbeMetadata> {
    let parsed_url = validate_http_url(raw_url)?;
    let headers = build_header_map(extra_headers);

    // Attempt 1: Lightweight HEAD request.
    let head_attempt = client
        .head(parsed_url.clone())
        .headers(headers.clone())
        .send()
        .await;

    if let Ok(resp) = head_attempt {
        let status = resp.status();
        if status.is_success() {
            let meta = extract_metadata_from_response(&resp, false);
            // If HEAD already gave us both length and explicit range support, we're done!
            if meta.content_length.is_some() && meta.supports_range {
                return Ok(meta);
            }
            // Otherwise confirm range capability via a 1-byte partial GET (many CDNs omit Accept-Ranges on HEAD).
            if let Ok(partial) = probe_partial_get(client, &meta.final_url, &headers).await {
                return Ok(merge_probe_metadata(meta, partial));
            }
            return Ok(meta);
        }

        if status == StatusCode::GONE || status == StatusCode::UNAUTHORIZED {
            return Err(VayulynError::LinkExpired {
                status: status.as_u16(),
                url: raw_url.to_string(),
            });
        }
        // For 405 Method Not Allowed, 501 Not Implemented, 403 on HEAD-only blocks, try partial GET below.
    }

    // Attempt 2: Partial GET `Range: bytes=0-0`.
    match probe_partial_get(client, parsed_url.as_str(), &headers).await {
        Ok(meta) => Ok(meta),
        Err(err @ VayulynError::LinkExpired { status, .. }) if status != 403 => Err(err),
        Err(_) => {
            // Attempt 3: Plain GET header-only fallback for eccentric servers that
            // reject both HEAD (405/501) and Range headers (400/403/416).
            probe_plain_get_headers(client, parsed_url.as_str(), &headers).await
        }
    }
}

async fn probe_plain_get_headers(
    client: &Client,
    url: &str,
    headers: &HeaderMap,
) -> Result<ProbeMetadata> {
    let resp = client.get(url).headers(headers.clone()).send().await?;
    let status = resp.status();

    if status == StatusCode::UNAUTHORIZED
        || status == StatusCode::FORBIDDEN
        || status == StatusCode::GONE
    {
        return Err(VayulynError::LinkExpired {
            status: status.as_u16(),
            url: url.to_string(),
        });
    }

    if !status.is_success() {
        return Err(VayulynError::HttpStatus {
            status: status.as_u16(),
            url: url.to_string(),
        });
    }

    // Response body is intentionally dropped immediately after inspecting headers.
    Ok(extract_metadata_from_response(&resp, false))
}

async fn probe_partial_get(
    client: &Client,
    url: &str,
    headers: &HeaderMap,
) -> Result<ProbeMetadata> {
    let mut req_headers = headers.clone();
    req_headers.insert(RANGE, HeaderValue::from_static("bytes=0-0"));

    let resp = client.get(url).headers(req_headers).send().await?;
    let status = resp.status();

    if status == StatusCode::UNAUTHORIZED
        || status == StatusCode::FORBIDDEN
        || status == StatusCode::GONE
    {
        return Err(VayulynError::LinkExpired {
            status: status.as_u16(),
            url: url.to_string(),
        });
    }

    if !status.is_success() && status != StatusCode::PARTIAL_CONTENT {
        return Err(VayulynError::HttpStatus {
            status: status.as_u16(),
            url: url.to_string(),
        });
    }

    let is_partial = status == StatusCode::PARTIAL_CONTENT;
    Ok(extract_metadata_from_response(&resp, is_partial))
}

fn extract_metadata_from_response(resp: &reqwest::Response, is_partial: bool) -> ProbeMetadata {
    let final_url = resp.url().to_string();
    let headers = resp.headers();

    let accept_ranges = headers
        .get(ACCEPT_RANGES)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("bytes"));

    let content_range_total = headers
        .get(CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(parse_content_range_total);

    let header_content_length = headers
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok());

    let content_length = if is_partial {
        content_range_total
    } else {
        content_range_total.or(header_content_length)
    };

    let filename = headers
        .get(CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok())
        .and_then(parse_content_disposition_filename)
        .map_or_else(
            || ProbeMetadata::filename_from_url(&final_url),
            |name| sanitize_filename(&name),
        );

    let etag = headers
        .get(ETAG)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string());

    let last_modified = headers
        .get(LAST_MODIFIED)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string());

    let content_type = headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string());

    ProbeMetadata {
        final_url,
        filename,
        content_length,
        supports_range: is_partial || accept_ranges,
        etag,
        last_modified,
        content_type,
    }
}

fn merge_probe_metadata(head: ProbeMetadata, partial: ProbeMetadata) -> ProbeMetadata {
    ProbeMetadata {
        final_url: partial.final_url,
        filename: if partial.filename == crate::sanitizer::DEFAULT_FALLBACK_FILENAME {
            head.filename
        } else {
            partial.filename
        },
        content_length: partial.content_length.or(head.content_length),
        supports_range: partial.supports_range || head.supports_range,
        etag: partial.etag.or(head.etag),
        last_modified: partial.last_modified.or(head.last_modified),
        content_type: partial.content_type.or(head.content_type),
    }
}

/// Parses total size from `Content-Range: bytes 0-0/123456`.
#[must_use]
pub fn parse_content_range_total(header_val: &str) -> Option<u64> {
    let (_, total_part) = header_val.rsplit_once('/')?;
    let trimmed = total_part.trim();
    if trimmed == "*" {
        return None;
    }
    trimmed.parse::<u64>().ok()
}

/// Extracts filename from RFC 6266 / RFC 5987 `Content-Disposition` header values.
///
/// Prefers `filename*=UTF-8''...` over legacy `filename="..."`.
#[must_use]
pub fn parse_content_disposition_filename(header_val: &str) -> Option<String> {
    let mut fallback: Option<String> = None;

    for part in header_val.split(';').map(str::trim) {
        if let Some((key, raw_val)) = part.split_once('=') {
            let key_lower = key.trim().to_ascii_lowercase();
            let val = raw_val.trim().trim_matches('"');

            if key_lower == "filename*" {
                // Format: charset'lang'percent-encoded-value (e.g., UTF-8''my%20file.zip)
                let encoded = val.rsplit_once('\'').map_or(val, |(_, tail)| tail);
                let decoded = percent_decode_utf8(encoded);
                if !decoded.is_empty() {
                    return Some(decoded);
                }
            } else if key_lower == "filename" && !val.is_empty() {
                fallback = Some(percent_decode_utf8(val));
            }
        }
    }

    fallback
}

/// Simple UTF-8 percent decoder (`%20` -> space, etc.) without extra dependencies.
#[must_use]
pub fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }

    String::from_utf8_lossy(&out).into_owned()
}

const fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_filename_from_signed_url() {
        let url = "https://cdn.example.com/releases/vayulyn%200.1.0.msi?token=abc123#top";
        assert_eq!(ProbeMetadata::filename_from_url(url), "vayulyn 0.1.0.msi");
    }

    #[test]
    fn parses_content_disposition_rfc5987_and_quoted() {
        let h1 =
            r#"attachment; filename="fallback.zip"; filename*=UTF-8''Vayulyn%20Release%20v1.zip"#;
        assert_eq!(
            parse_content_disposition_filename(h1).as_deref(),
            Some("Vayulyn Release v1.zip")
        );

        let h2 = r#"attachment; filename="../../evil.exe""#;
        assert_eq!(
            parse_content_disposition_filename(h2).as_deref(),
            Some("../../evil.exe")
        );
    }

    #[test]
    fn parses_content_range_header() {
        assert_eq!(
            parse_content_range_total("bytes 0-0/1048576"),
            Some(1_048_576)
        );
        assert_eq!(parse_content_range_total("bytes 0-0/*"), None);
    }
}
