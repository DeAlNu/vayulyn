//! Modular, transparent direct-download link resolver for file-hoster landing pages.
//!
//! When a URL points to an HTML download landing page (e.g. `https://host/id#archive.part01.rar`)
//! rather than a direct binary stream, this module inspects the landing page cleanly to locate
//! the direct download URL while preserving `Referer` and session cookies.
//!
//! Safety & compliance:
//! - Never circumvents CAPTCHAs, proof-of-work challenges, or access controls.
//! - If a CAPTCHA or bot-check gate is present, returns a clear `PermissionDenied` error
//!   so the user can handle it directly in a browser instead of downloading a corrupted HTML file.

use std::collections::BTreeMap;
use std::path::Path;

use reqwest::header::{ACCEPT, ACCEPT_LANGUAGE, CONTENT_TYPE, COOKIE, REFERER, SET_COOKIE};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::error::{Result, VayulynError};
use crate::probe::{build_header_map, probe_url, validate_http_url, ProbeMetadata};
use crate::sanitizer::sanitize_filename;

const MAX_LANDING_HTML_BYTES: usize = 512 * 1024;

/// Result of resolving a candidate URL into a direct downloadable binary target.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedTarget {
    /// Original URL supplied by the user (often a landing page).
    pub original_url: String,
    /// Direct binary download URL (same as `metadata.final_url`).
    pub direct_url: String,
    /// Probed metadata of the direct binary target.
    pub metadata: ProbeMetadata,
    /// Extra headers (`Referer`, session `Cookie`) required to fetch `direct_url`.
    pub extra_headers: BTreeMap<String, String>,
    /// `true` if the URL was transformed or extracted from an HTML landing page.
    pub was_resolved: bool,
}

/// Returns `true` when an HTTP `Content-Type` indicates an HTML page rather than a binary file.
#[must_use]
pub fn is_html_content_type(content_type: Option<&str>) -> bool {
    let Some(ct) = content_type else {
        return false;
    };
    let lower = ct.to_ascii_lowercase();
    lower.contains("text/html") || lower.contains("application/xhtml+xml")
}

/// Extracts a human-readable sanitized filename from a URL `#fragment` if it looks like a file
/// (e.g., `https://host.example/abc123#My_Archive.part01.rar` -> `Some("My_Archive.part01.rar")`).
#[must_use]
pub fn extract_fragment_filename(raw_url: &str) -> Option<String> {
    let (_, fragment) = raw_url.split_once('#')?;
    let trimmed = fragment.trim();
    if trimmed.is_empty() || trimmed.contains('/') || trimmed.contains('=') || trimmed.len() > 220 {
        return None;
    }

    let decoded = percent_decode_basic(trimmed);
    let ext = Path::new(&decoded)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)?;

    if !(1..=10).contains(&ext.len()) || !ext.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    if matches!(ext.as_str(), "html" | "htm" | "php" | "asp" | "aspx") {
        return None;
    }

    let sanitized = sanitize_filename(&decoded);
    if sanitized == "download.bin" {
        None
    } else {
        Some(sanitized)
    }
}

/// Checks deterministic URL transforms (e.g., Pixeldrain `/u/<id>`, Dropbox `dl=0`, GitHub `blob`).
#[must_use]
pub fn try_deterministic_direct_url(raw_url: &str) -> Option<String> {
    let parsed = Url::parse(raw_url).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    let path = parsed.path();

    if (host == "pixeldrain.com" || host == "www.pixeldrain.com") && path.starts_with("/u/") {
        let id = path.trim_start_matches("/u/").trim_matches('/');
        if !id.is_empty() && !id.contains('/') {
            return Some(format!("https://pixeldrain.com/api/file/{id}?download"));
        }
    }

    if host.ends_with("dropbox.com") && parsed.query().is_some_and(|q| q.contains("dl=0")) {
        let mut updated = parsed.clone();
        let pairs: Vec<(String, String)> = parsed
            .query_pairs()
            .map(|(k, v)| {
                if k == "dl" {
                    (k.into_owned(), "1".to_string())
                } else {
                    (k.into_owned(), v.into_owned())
                }
            })
            .collect();
        updated.query_pairs_mut().clear().extend_pairs(pairs);
        return Some(updated.to_string());
    }

    if host == "github.com" {
        let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        if segs.len() >= 5 && segs[2] == "blob" {
            let owner = segs[0];
            let repo = segs[1];
            let rest = segs[3..].join("/");
            return Some(format!(
                "https://raw.githubusercontent.com/{owner}/{repo}/{rest}"
            ));
        }
    }

    if host == "drive.google.com" && path.starts_with("/file/d/") {
        let rest = path.trim_start_matches("/file/d/");
        if let Some(id) = rest.split('/').next() {
            if !id.is_empty() {
                return Some(format!(
                    "https://drive.google.com/uc?export=download&id={id}"
                ));
            }
        }
    }

    None
}

/// Checks if an HTML page indicates an interactive CAPTCHA / human verification gate.
#[must_use]
pub fn detects_captcha_gate(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    lower.contains("cf-turnstile")
        || lower.contains("challenges.cloudflare.com")
        || lower.contains("g-recaptcha")
        || lower.contains("h-captcha")
        || lower.contains("verify you are human")
        || lower.contains("just a moment...")
}

/// Checks if an HTML landing page explicitly reports a dead/missing file.
#[must_use]
pub fn detects_offline_page(html: &str) -> Option<&'static str> {
    let lower = html.to_ascii_lowercase();
    if lower.contains("file not found")
        || lower.contains("file has been deleted")
        || lower.contains("file was removed")
        || lower.contains("404 not found")
    {
        return Some("File not found or deleted on host");
    }
    if lower.contains("rate limit exceeded") || lower.contains("too many requests") {
        return Some("Host rate limit exceeded — retry later");
    }
    None
}

/// Extracts a direct file download URL from a file-hoster HTML landing page using
/// standard non-circumvention patterns (`window.open`, `download` anchors, `meta refresh`).
#[must_use]
pub fn extract_direct_url_from_html(html: &str, base_url: &str) -> Option<String> {
    let normalized = html.replace("&amp;", "&").replace("\\/", "/");

    if let Some(found) = extract_js_call_url(&normalized, "window.open(", base_url) {
        return Some(found);
    }

    if let Some(found) = extract_download_anchor_url(&normalized, base_url) {
        return Some(found);
    }

    for marker in [
        "location.href=",
        "location.href =",
        "window.location=",
        "window.location =",
    ] {
        if let Some(found) = extract_quoted_url_after(&normalized, marker, base_url) {
            return Some(found);
        }
    }

    if let Some(found) = extract_meta_refresh_url(&normalized, base_url) {
        return Some(found);
    }

    None
}

/// Returns `true` if a URL looks like an HTML download landing page rather than a direct binary.
///
/// Matches URLs that carry a `#fragment` filename (e.g., `https://host/id#archive.part01.rar`)
/// or whose path lacks a file extension (e.g., `https://host/wszukvntl6f3`).
#[must_use]
pub fn looks_like_landing_page_url(clean_url: &str, has_fragment_name: bool) -> bool {
    if has_fragment_name {
        return true;
    }
    let Ok(parsed) = Url::parse(clean_url) else {
        return false;
    };
    let last_segment = parsed
        .path_segments()
        .and_then(|mut s| s.next_back())
        .unwrap_or("");
    if last_segment.is_empty() {
        return true;
    }
    Path::new(last_segment).extension().is_none()
}

/// Checks HTTP status and response body for Cloudflare/CAPTCHA gates on `403`/`503` responses.
fn classify_failed_landing_status(status: u16, url: &str, body_html: &str) -> VayulynError {
    if (status == 403 || status == 503) && detects_captcha_gate(body_html) {
        return VayulynError::Io(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!(
                "Host requires browser verification (HTTP {status} / CAPTCHA check) — open in browser or use Vayulyn Extension"
            ),
        ));
    }
    if matches!(status, 401 | 403 | 410) {
        return VayulynError::LinkExpired {
            status,
            url: url.to_string(),
        };
    }
    VayulynError::HttpStatus {
        status,
        url: url.to_string(),
    }
}

/// Resolves a URL to its direct binary download target, inspecting HTML landing pages when needed.
#[allow(clippy::too_many_lines)]
pub async fn resolve_direct_download(
    client: &Client,
    raw_url: &str,
    extra_headers: &BTreeMap<String, String>,
) -> Result<ResolvedTarget> {
    let _ = validate_http_url(raw_url)?;
    let fragment_name = extract_fragment_filename(raw_url);
    let clean_request_url = raw_url.split('#').next().unwrap_or(raw_url).to_string();

    if let Some(direct_candidate) = try_deterministic_direct_url(&clean_request_url) {
        if let Ok(mut meta) = probe_url(client, &direct_candidate, extra_headers).await {
            if !is_html_content_type(meta.content_type.as_deref()) {
                apply_preferred_filename(&mut meta, fragment_name.as_deref());
                return Ok(ResolvedTarget {
                    original_url: raw_url.to_string(),
                    direct_url: meta.final_url.clone(),
                    metadata: meta,
                    extra_headers: extra_headers.clone(),
                    was_resolved: true,
                });
            }
        }
    }

    let is_likely_landing =
        looks_like_landing_page_url(&clean_request_url, fragment_name.is_some());
    let mut initial_meta: Option<ProbeMetadata> = None;

    if !is_likely_landing {
        match probe_url(client, &clean_request_url, extra_headers).await {
            Ok(mut meta) => {
                if !is_html_content_type(meta.content_type.as_deref()) {
                    apply_preferred_filename(&mut meta, fragment_name.as_deref());
                    return Ok(ResolvedTarget {
                        original_url: raw_url.to_string(),
                        direct_url: meta.final_url.clone(),
                        metadata: meta,
                        extra_headers: extra_headers.clone(),
                        was_resolved: false,
                    });
                }
                initial_meta = Some(meta);
            }
            Err(VayulynError::LinkExpired { status: 403, .. }) => {
                // Fall through to plain GET landing-page check in case server rejects HEAD/Range.
            }
            Err(err) => return Err(err),
        }
    }

    let mut headers = build_header_map(extra_headers);
    if !headers.contains_key(ACCEPT) {
        headers.insert(
            ACCEPT,
            reqwest::header::HeaderValue::from_static(
                "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
            ),
        );
    }
    if !headers.contains_key(ACCEPT_LANGUAGE) {
        headers.insert(
            ACCEPT_LANGUAGE,
            reqwest::header::HeaderValue::from_static("en-US,en;q=0.9"),
        );
    }
    headers
        .entry(reqwest::header::HeaderName::from_static("sec-fetch-dest"))
        .or_insert_with(|| reqwest::header::HeaderValue::from_static("document"));
    headers
        .entry(reqwest::header::HeaderName::from_static("sec-fetch-mode"))
        .or_insert_with(|| reqwest::header::HeaderValue::from_static("navigate"));
    headers
        .entry(reqwest::header::HeaderName::from_static("sec-fetch-site"))
        .or_insert_with(|| reqwest::header::HeaderValue::from_static("none"));
    headers
        .entry(reqwest::header::HeaderName::from_static(
            "upgrade-insecure-requests",
        ))
        .or_insert_with(|| reqwest::header::HeaderValue::from_static("1"));

    let resp = client
        .get(&clean_request_url)
        .headers(headers)
        .send()
        .await?;
    let status = resp.status();
    let landing_final_url = resp.url().to_string();

    if !status.is_success() {
        let code = status.as_u16();
        let body_text = if code == 403 || code == 503 {
            resp.bytes().await.map_or_default(|b| {
                String::from_utf8_lossy(&b[..b.len().min(MAX_LANDING_HTML_BYTES)]).into_owned()
            })
        } else {
            String::new()
        };
        return Err(classify_failed_landing_status(
            code,
            &clean_request_url,
            &body_text,
        ));
    }

    let mut merged_headers = extra_headers.clone();
    merged_headers
        .entry(REFERER.as_str().to_string())
        .or_insert_with(|| landing_final_url.clone());

    let mut set_cookies: Vec<String> = Vec::new();
    for val in resp.headers().get_all(SET_COOKIE) {
        if let Ok(s) = val.to_str() {
            if let Some(pair) = s.split(';').next() {
                let trimmed = pair.trim();
                if !trimmed.is_empty() {
                    set_cookies.push(trimmed.to_string());
                }
            }
        }
    }
    if !set_cookies.is_empty() {
        let cookie_str = set_cookies.join("; ");
        merged_headers
            .entry(COOKIE.as_str().to_string())
            .and_modify(|existing| {
                if !existing.is_empty() {
                    existing.push_str("; ");
                }
                existing.push_str(&cookie_str);
            })
            .or_insert(cookie_str);
    }

    let get_ct = resp
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(ToString::to_string);
    if !is_html_content_type(get_ct.as_deref()) {
        let mut meta = probe_url(client, &landing_final_url, &merged_headers).await?;
        apply_preferred_filename(&mut meta, fragment_name.as_deref());
        return Ok(ResolvedTarget {
            original_url: raw_url.to_string(),
            direct_url: meta.final_url.clone(),
            metadata: meta,
            extra_headers: merged_headers,
            was_resolved: true,
        });
    }

    let bytes = resp.bytes().await?;
    let capped = &bytes[..bytes.len().min(MAX_LANDING_HTML_BYTES)];
    let html = String::from_utf8_lossy(capped);

    if let Some(offline_reason) = detects_offline_page(&html) {
        return Err(VayulynError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            offline_reason,
        )));
    }

    if let Some(extracted_url) = extract_direct_url_from_html(&html, &landing_final_url) {
        let mut resolved_meta = probe_url(client, &extracted_url, &merged_headers).await?;
        if !is_html_content_type(resolved_meta.content_type.as_deref()) {
            apply_preferred_filename(&mut resolved_meta, fragment_name.as_deref());
            return Ok(ResolvedTarget {
                original_url: raw_url.to_string(),
                direct_url: resolved_meta.final_url.clone(),
                metadata: resolved_meta,
                extra_headers: merged_headers,
                was_resolved: true,
            });
        }
    }

    if detects_captcha_gate(&html) {
        return Err(VayulynError::Io(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "Host requires browser verification (CAPTCHA check) — open in browser or use Vayulyn Extension",
        )));
    }

    if fragment_name.is_some() {
        return Err(VayulynError::Io(std::io::Error::other(
            "Host returned an HTML page and no direct download link could be resolved",
        )));
    }

    let fallback_meta = initial_meta.unwrap_or_else(|| ProbeMetadata {
        final_url: landing_final_url.clone(),
        filename: ProbeMetadata::filename_from_url(&landing_final_url),
        content_length: None,
        supports_range: false,
        etag: None,
        last_modified: None,
        content_type: get_ct,
    });

    Ok(ResolvedTarget {
        original_url: raw_url.to_string(),
        direct_url: fallback_meta.final_url.clone(),
        metadata: fallback_meta,
        extra_headers: merged_headers,
        was_resolved: false,
    })
}

fn apply_preferred_filename(meta: &mut ProbeMetadata, fragment_name: Option<&str>) {
    let Some(frag) = fragment_name else {
        return;
    };
    let current_has_ext = Path::new(&meta.filename).extension().is_some();
    if !current_has_ext || meta.filename == "download.bin" || meta.filename.len() <= 16 {
        meta.filename = sanitize_filename(frag);
    }
}

fn resolve_candidate(raw: &str, base_url: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('#')
        || trimmed.starts_with("javascript:")
        || trimmed.starts_with("mailto:")
    {
        return None;
    }
    let resolved = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        Url::parse(trimmed).ok()?
    } else {
        let base = Url::parse(base_url).ok()?;
        base.join(trimmed).ok()?
    };
    if !matches!(resolved.scheme(), "http" | "https") {
        return None;
    }
    let s = resolved.to_string();
    let lower = s.to_ascii_lowercase();
    let clean_path = lower.split('?').next().unwrap_or(&lower);
    let is_web_asset = Path::new(clean_path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| matches!(ext, "css" | "js" | "ico"));
    if is_web_asset
        || lower.contains("google-analytics")
        || lower.contains("googletagmanager")
        || lower.contains("doubleclick.net")
    {
        return None;
    }
    Some(s)
}

fn extract_js_call_url(html: &str, call_prefix: &str, base_url: &str) -> Option<String> {
    let mut search_from = 0;
    let mut fallback: Option<String> = None;

    while let Some(rel) = html[search_from..].find(call_prefix) {
        let idx = search_from + rel + call_prefix.len();
        search_from = idx;
        let rest = html[idx..].trim_start();
        let quote = rest.chars().next()?;
        if quote != '"' && quote != '\'' {
            continue;
        }
        let after_quote = &rest[quote.len_utf8()..];
        let Some(end_q) = after_quote.find(quote) else {
            continue;
        };
        let raw_url = &after_quote[..end_q];
        if let Some(candidate) = resolve_candidate(raw_url, base_url) {
            let lower = candidate.to_ascii_lowercase();
            if lower.contains("/dl/")
                || lower.contains("/download")
                || lower.contains("download=")
                || has_binary_extension(&lower)
            {
                return Some(candidate);
            }
            if fallback.is_none() {
                if let (Ok(base), Ok(cand)) = (Url::parse(base_url), Url::parse(&candidate)) {
                    if base.host_str() == cand.host_str() {
                        fallback = Some(candidate);
                    }
                }
            }
        }
    }

    fallback
}

fn extract_download_anchor_url(html: &str, base_url: &str) -> Option<String> {
    let lower_html = html.to_ascii_lowercase();
    let mut search_from = 0;
    let mut fallback: Option<String> = None;

    while let Some(rel) = lower_html[search_from..].find("<a ") {
        let tag_start = search_from + rel;
        let Some(tag_end_rel) = lower_html[tag_start..].find('>') else {
            break;
        };
        let tag_end = tag_start + tag_end_rel + 1;
        search_from = tag_end;

        let tag_orig = &html[tag_start..tag_end];
        let tag_lower = &lower_html[tag_start..tag_end];

        let Some(href) = extract_attr_value(tag_orig, tag_lower, "href=") else {
            continue;
        };
        let Some(candidate) = resolve_candidate(&href, base_url) else {
            continue;
        };
        let cand_lower = candidate.to_ascii_lowercase();

        let is_explicit_download = tag_lower.contains(" download")
            || tag_lower.contains("id=\"downloadbutton\"")
            || tag_lower.contains("aria-label=\"download file\"")
            || cand_lower.contains("/dl/")
            || cand_lower.contains("download.mediafire.com")
            || cand_lower.contains("/api/file/");

        if is_explicit_download {
            return Some(candidate);
        }

        if fallback.is_none()
            && (cand_lower.contains("/download") || has_binary_extension(&cand_lower))
        {
            fallback = Some(candidate);
        }
    }

    fallback
}

fn extract_attr_value(tag_orig: &str, tag_lower: &str, attr_eq: &str) -> Option<String> {
    let idx = tag_lower.find(attr_eq)? + attr_eq.len();
    let rest = tag_orig[idx..].trim_start();
    let first = rest.chars().next()?;
    if first == '"' || first == '\'' {
        let after = &rest[first.len_utf8()..];
        let end = after.find(first)?;
        Some(after[..end].to_string())
    } else {
        let end = rest
            .find(|c: char| c.is_whitespace() || c == '>')
            .unwrap_or(rest.len());
        Some(rest[..end].to_string())
    }
}

fn extract_quoted_url_after(html: &str, marker: &str, base_url: &str) -> Option<String> {
    let mut search_from = 0;
    while let Some(rel) = html[search_from..].find(marker) {
        let idx = search_from + rel + marker.len();
        search_from = idx;
        let rest = html[idx..].trim_start();
        let Some(q) = rest.chars().next() else {
            continue;
        };
        if q != '"' && q != '\'' {
            continue;
        }
        let after = &rest[q.len_utf8()..];
        let Some(end) = after.find(q) else {
            continue;
        };
        if let Some(candidate) = resolve_candidate(&after[..end], base_url) {
            let lower = candidate.to_ascii_lowercase();
            if lower.contains("/dl/") || lower.contains("/download") || has_binary_extension(&lower)
            {
                return Some(candidate);
            }
        }
    }
    None
}

fn extract_meta_refresh_url(html: &str, base_url: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let pos = lower
        .find("http-equiv=\"refresh\"")
        .or_else(|| lower.find("http-equiv='refresh'"))?;
    let window_end = (pos + 400).min(html.len());
    let snippet_orig = &html[pos..window_end];
    let snippet_lower = &lower[pos..window_end];
    let url_idx = snippet_lower.find("url=")? + 4;
    let rest = snippet_orig[url_idx..].trim_start();
    let end = rest
        .find(|c: char| matches!(c, '"' | '\'' | '>' | ';') || c.is_whitespace())
        .unwrap_or(rest.len());
    resolve_candidate(&rest[..end], base_url)
}

fn has_binary_extension(url_lower: &str) -> bool {
    let clean = url_lower
        .split('#')
        .next()
        .unwrap_or(url_lower)
        .split('?')
        .next()
        .unwrap_or(url_lower);
    let Some(ext) = Path::new(clean).extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext,
        "rar"
            | "zip"
            | "7z"
            | "bin"
            | "iso"
            | "exe"
            | "msi"
            | "tar"
            | "gz"
            | "xz"
            | "zst"
            | "mp4"
            | "mkv"
            | "mp3"
            | "flac"
            | "pdf"
            | "apk"
            | "dmg"
            | "deb"
            | "rpm"
    )
}

fn percent_decode_basic(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex_str, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_fragment_filename_from_hoster_links() {
        let u = "https://fuckingfast.co/l17p2ecpnu6f#Crimson_Desert_Enhanced_--_fitgirl-repacks.site_--_.part01.rar";
        assert_eq!(
            extract_fragment_filename(u).as_deref(),
            Some("Crimson_Desert_Enhanced_--_fitgirl-repacks.site_--_.part01.rar")
        );
        assert_eq!(
            extract_fragment_filename("https://example.com/page#section-2"),
            None
        );
    }

    #[test]
    fn extracts_window_open_direct_download_link_from_hoster_html() {
        let html = r#"
            <html><body>
            <script>
              function download() {
                window.open("https://fuckingfast.co/dl/abc987token654", "_self");
              }
            </script>
            </body></html>
        "#;
        let found = extract_direct_url_from_html(html, "https://fuckingfast.co/l17p2ecpnu6f");
        assert_eq!(
            found.as_deref(),
            Some("https://fuckingfast.co/dl/abc987token654")
        );
    }

    #[test]
    fn extracts_mediafire_and_pixeldrain_direct_urls() {
        let mf_html = r#"<a class="input popsok" aria-label="Download file" href="https://download2280.mediafire.com/xyz/test.7z" id="downloadButton">Download</a>"#;
        assert_eq!(
            extract_direct_url_from_html(
                mf_html,
                "https://www.mediafire.com/file/abc/test.7z/file"
            )
            .as_deref(),
            Some("https://download2280.mediafire.com/xyz/test.7z")
        );
        assert_eq!(
            try_deterministic_direct_url("https://pixeldrain.com/u/AbCd1234").as_deref(),
            Some("https://pixeldrain.com/api/file/AbCd1234?download")
        );
    }

    #[test]
    fn detects_captcha_and_offline_pages() {
        assert!(detects_captcha_gate("<div class=\"cf-turnstile\"></div>"));
        assert!(detects_offline_page("<h1>404 File Not Found</h1>").is_some());
    }

    #[test]
    fn identifies_landing_page_urls_and_cloudflare_403_errors() {
        assert!(looks_like_landing_page_url(
            "https://fuckingfast.co/wszukvntl6f3",
            true
        ));
        assert!(looks_like_landing_page_url(
            "https://fuckingfast.co/wszukvntl6f3",
            false
        ));
        assert!(!looks_like_landing_page_url(
            "https://cdn.example.com/archive.part01.rar",
            false
        ));

        let err = classify_failed_landing_status(
            403,
            "https://host.example/abc",
            "<html><title>Just a moment...</title><div class=\"cf-turnstile\"></div></html>",
        );
        let msg = err.to_string();
        assert!(msg.contains("HTTP 403"));
        assert!(msg.contains("CAPTCHA"));

        let plain_403 = classify_failed_landing_status(
            403,
            "https://host.example/expired",
            "<html><body>Forbidden</body></html>",
        );
        assert!(matches!(
            plain_403,
            VayulynError::LinkExpired { status: 403, .. }
        ));
    }
}
