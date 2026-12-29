//! JDownloader-Pro Grade HTML/JSON/Markdown Deep `LinkGrabber`, Multi-Part Package Analyzer,
//! Batch Pattern Expander, and Hoster-Aware Concurrent Live Link Verifier.
//!
//! Capabilities:
//! - Extracts links from raw HTML (`href="..."`, `src="..."`, `data-url="..."`), JSON
//!   escaped URLs (`https:\/\/...`), Markdown links, and unstructured clipboard text.
//! - Extracts true human filenames from `#fragment` tags (e.g. `https://host/id#Archive.part01.rar`)
//!   and `<a>` anchor labels, detects multi-part sequence numbers (`.part01`..`.part42`),
//!   separates core archive parts from optional/bonus/voiceover files, and suggests a clean
//!   package subfolder name automatically.
//! - Expands IDM-style numeric (`[01..10]`) and alphabetic (`[a..e]`) patterns.
//! - Concurrently probes and resolves file-hoster landing pages (`verify_batch_urls`) to report
//!   Online/Offline/CAPTCHA status, direct binary URL, true filename, byte size, and range support.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

use reqwest::Client;
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::hooks::FileCategory;
use crate::probe::{probe_url, ProbeMetadata};
use crate::resolver::{extract_fragment_filename, is_html_content_type, resolve_direct_download};
use crate::sanitizer::sanitize_filename;

/// Maximum URLs generated from a single batch pattern to prevent accidental overload.
pub const MAX_BATCH_EXPANSION: usize = 500;

/// A candidate URL discovered by the deep `LinkGrabber` before live network verification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrabbedLink {
    pub url: String,
    pub guessed_filename: String,
    pub category: FileCategory,
    /// `true` for obvious downloadable assets (archives, media, installers, docs, streams, or file paths);
    /// `false` for web scaffolding (`.css`, `.js`, `.svg`, `.woff2`, analytics).
    pub likely_downloadable: bool,
    /// `true` for optional/bonus/language packs (e.g., `optional`, `selective`, `bonus`, `-vo.bin`).
    #[serde(default)]
    pub is_optional: bool,
    /// Parsed multi-part archive index if present (e.g. `.part01.rar` -> `Some(1)`).
    #[serde(default)]
    pub part_number: Option<u32>,
}

/// Complete package analysis returned by [`extract_grabbed_batch`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GrabbedBatch {
    pub links: Vec<GrabbedLink>,
    pub suggested_package: Option<String>,
    pub core_count: usize,
    pub optional_count: usize,
}

/// Live network verification result for a single candidate link.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifiedLink {
    pub url: String,
    pub online: bool,
    pub filename: String,
    pub content_length: Option<u64>,
    pub supports_range: bool,
    pub content_type: Option<String>,
    pub category: FileCategory,
    #[serde(default)]
    pub resolved_url: Option<String>,
    #[serde(default)]
    pub was_resolved: bool,
    #[serde(default)]
    pub needs_browser: bool,
    pub error: Option<String>,
}

const NOISE_EXTENSIONS: &[&str] = &[
    "css",
    "js",
    "mjs",
    "cjs",
    "map",
    "woff",
    "woff2",
    "ttf",
    "otf",
    "eot",
    "ico",
    "xml",
    "rss",
    "atom",
    "webmanifest",
];

/// Expands numeric `[01..10]` or alphabetic `[a..f]` patterns in a URL template.
#[must_use]
pub fn expand_pattern(template: &str) -> Vec<String> {
    let trimmed = template.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    let Some(open) = trimmed.find('[') else {
        return vec![trimmed.to_string()];
    };
    let Some(rel_close) = trimmed[open + 1..].find(']') else {
        return vec![trimmed.to_string()];
    };
    let close = open + 1 + rel_close;
    let inner = &trimmed[open + 1..close];
    let Some((start_raw, end_raw)) = inner.split_once("..") else {
        return vec![trimmed.to_string()];
    };

    let prefix = &trimmed[..open];
    let suffix = &trimmed[close + 1..];
    let start_s = start_raw.trim();
    let end_s = end_raw.trim();

    if let (Ok(start_num), Ok(end_num)) = (start_s.parse::<u64>(), end_s.parse::<u64>()) {
        if start_num <= end_num {
            let pad_width = if start_s.starts_with('0') && start_s.len() > 1 {
                start_s.len()
            } else {
                0
            };
            let mut out = Vec::new();
            for n in start_num..=end_num {
                if out.len() >= MAX_BATCH_EXPANSION {
                    break;
                }
                let formatted = if pad_width > 0 {
                    format!("{n:0pad_width$}")
                } else {
                    n.to_string()
                };
                out.push(format!("{prefix}{formatted}{suffix}"));
            }
            return out;
        }
    }

    let start_chars: Vec<char> = start_s.chars().collect();
    let end_chars: Vec<char> = end_s.chars().collect();
    if start_chars.len() == 1 && end_chars.len() == 1 {
        let sc = start_chars[0];
        let ec = end_chars[0];
        if sc.is_ascii_alphabetic()
            && ec.is_ascii_alphabetic()
            && sc.is_ascii_lowercase() == ec.is_ascii_lowercase()
            && sc <= ec
        {
            let mut out = Vec::new();
            for b in (sc as u8)..=(ec as u8) {
                if out.len() >= MAX_BATCH_EXPANSION {
                    break;
                }
                out.push(format!("{prefix}{}{suffix}", b as char));
            }
            return out;
        }
    }

    vec![trimmed.to_string()]
}

/// Deeply extracts and classifies all unique HTTP(S) URLs from raw HTML snippets,
/// JSON payloads, Markdown, or plain clipboard text, expanding any `[start..end]` patterns.
#[must_use]
pub fn extract_grabbed_links(raw_input: &str) -> Vec<GrabbedLink> {
    let normalized = raw_input
        .replace("&amp;", "&")
        .replace("&#38;", "&")
        .replace("\\/", "/");

    let anchor_labels = extract_anchor_text_map(&normalized);

    let mut seen = BTreeSet::new();
    let mut results = Vec::new();

    let bytes = normalized.as_bytes();
    let mut pos = 0;
    while pos < bytes.len() {
        let rem = &normalized[pos..];
        let next_http = rem.find("http://");
        let next_https = rem.find("https://");
        let rel_start = match (next_http, next_https) {
            (Some(a), Some(b)) => a.min(b),
            (Some(a), None) => a,
            (None, Some(b)) => b,
            (None, None) => break,
        };

        let abs_start = pos + rel_start;
        let tail = &normalized[abs_start..];
        let end_rel = tail
            .find(|c: char| {
                c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '`' | '{' | '}' | '\\')
            })
            .unwrap_or(tail.len());

        let candidate = tail[..end_rel].trim_end_matches([',', ';', ')', '.', '!']);
        pos = abs_start + end_rel.max(1);

        if candidate.len() <= 8 {
            continue;
        }

        for expanded in expand_pattern(candidate) {
            if url::Url::parse(&expanded).is_ok() && seen.insert(expanded.clone()) {
                let guessed_filename = extract_fragment_filename(&expanded)
                    .or_else(|| {
                        anchor_labels
                            .get(&expanded)
                            .and_then(|label| filename_from_anchor_label(label))
                    })
                    .unwrap_or_else(|| ProbeMetadata::filename_from_url(&expanded));

                let category = FileCategory::from_filename(&guessed_filename);
                let likely_downloadable = is_likely_downloadable(&expanded, &guessed_filename);
                let is_optional = detect_optional_file(&guessed_filename);
                let part_number = parse_part_number(&guessed_filename);

                results.push(GrabbedLink {
                    url: expanded,
                    guessed_filename,
                    category,
                    likely_downloadable,
                    is_optional,
                    part_number,
                });
            }
        }
    }

    results
}

/// Extracts links AND computes package-level grouping metadata (suggested subfolder name,
/// core vs optional counts) for multi-part batch downloads.
#[must_use]
pub fn extract_grabbed_batch(raw_input: &str) -> GrabbedBatch {
    let links = extract_grabbed_links(raw_input);
    let suggested_package = suggest_package_name(&links);
    let core_count = links
        .iter()
        .filter(|l| l.likely_downloadable && !l.is_optional)
        .count();
    let optional_count = links
        .iter()
        .filter(|l| l.likely_downloadable && l.is_optional)
        .count();
    GrabbedBatch {
        links,
        suggested_package,
        core_count,
        optional_count,
    }
}

/// Suggests a clean folder name for a multi-part batch (e.g., `Crimson_Desert_Enhanced`).
#[must_use]
pub fn suggest_package_name(links: &[GrabbedLink]) -> Option<String> {
    let names: Vec<&str> = links
        .iter()
        .filter(|l| l.likely_downloadable && !l.is_optional)
        .map(|l| l.guessed_filename.as_str())
        .collect();

    if names.len() < 2 {
        return None;
    }

    let first = names[0];
    let mut prefix_len = first.len();
    for other in &names[1..] {
        prefix_len = first
            .char_indices()
            .zip(other.chars())
            .take_while(|((_, a), b)| a == b)
            .last()
            .map_or(0, |((idx, ch), _)| idx + ch.len_utf8())
            .min(prefix_len);
    }

    let raw_prefix = &first[..prefix_len];
    // Trim common release/part separators like `--`, `_--_`, `.part`, trailing underscores/dashes
    let mut cleaned = raw_prefix.split("--").next().unwrap_or(raw_prefix);
    if let Some(before_part) = cleaned.to_ascii_lowercase().find(".part") {
        cleaned = &cleaned[..before_part];
    }
    let trimmed = cleaned.trim_matches(|c: char| matches!(c, '_' | '-' | '.' | ' '));
    if trimmed.len() < 3 {
        return None;
    }

    let safe = sanitize_filename(trimmed);
    if safe.len() < 3 || safe == "download.bin" {
        None
    } else {
        Some(safe)
    }
}

/// Convenience helper returning only the deduplicated URL strings.
#[must_use]
pub fn extract_and_expand_urls(raw_text: &str) -> Vec<String> {
    extract_grabbed_links(raw_text)
        .into_iter()
        .map(|g| g.url)
        .collect()
}

/// Concurrently probes (and optionally resolves file-hoster landing pages for) up to
/// `max_concurrency` candidate URLs to verify reachability, true filenames, file sizes,
/// and multi-segment range capability before queuing downloads.
///
/// Includes:
/// - **Per-host polite concurrency cap (2 max + 300ms stagger)** on remote hosts to avoid
///   tripping Cloudflare / hoster rate limits (loopback `127.0.0.1` / `localhost` runs unthrottled).
/// - **Per-host CAPTCHA circuit-breaker:** after 3 consecutive CAPTCHA/browser-verification gates
///   on the same remote host, remaining URLs for that host short-circuit cleanly with `needs_browser=true`.
/// - **Per-URL header override support** via [`verify_batch_urls_with_headers`].
pub async fn verify_batch_urls(
    client: &Client,
    urls: &[String],
    headers: &BTreeMap<String, String>,
    max_concurrency: usize,
    resolve_hosters: bool,
) -> Vec<VerifiedLink> {
    let pairs: Vec<(String, BTreeMap<String, String>)> =
        urls.iter().map(|u| (u.clone(), headers.clone())).collect();
    verify_batch_urls_with_headers(client, &pairs, max_concurrency, resolve_hosters).await
}

/// Host-aware variant of [`verify_batch_urls`] allowing distinct session headers per URL.
#[allow(clippy::too_many_lines)]
pub async fn verify_batch_urls_with_headers(
    client: &Client,
    url_headers: &[(String, BTreeMap<String, String>)],
    max_concurrency: usize,
    resolve_hosters: bool,
) -> Vec<VerifiedLink> {
    use std::collections::HashMap;
    use std::sync::Arc;
    use tokio::sync::Mutex;

    let sem = Arc::new(Semaphore::new(max_concurrency.max(1)));
    let host_sems: Arc<Mutex<HashMap<String, Arc<Semaphore>>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let host_captcha_streak: Arc<Mutex<HashMap<String, usize>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let mut set = JoinSet::new();

    for (idx, (url, hdrs)) in url_headers.iter().enumerate() {
        let cli = client.clone();
        let u = url.clone();
        let hdrs = hdrs.clone();
        let sem_ref = Arc::clone(&sem);
        let host_sems_ref = Arc::clone(&host_sems);
        let captcha_ref = Arc::clone(&host_captcha_streak);

        set.spawn(async move {
            let host = extract_verify_host(&u);
            let is_loopback =
                host == "127.0.0.1" || host == "localhost" || host == "::1" || host == "[::1]";
            let frag_guess = extract_fragment_filename(&u);

            // Fast-fail via per-host CAPTCHA circuit-breaker (avoids hammering Cloudflare 40+ times).
            let tripped = captcha_ref
                .lock()
                .await
                .get(&host)
                .copied()
                .is_some_and(|n| n >= 3);
            if tripped && resolve_hosters {
                let guess = frag_guess.unwrap_or_else(|| ProbeMetadata::filename_from_url(&u));
                return (
                    idx,
                    VerifiedLink {
                        url: u,
                        online: false,
                        category: FileCategory::from_filename(&guess),
                        filename: guess,
                        content_length: None,
                        supports_range: false,
                        content_type: None,
                        resolved_url: None,
                        was_resolved: false,
                        needs_browser: true,
                        error: Some(
                            "Skipped: host requires browser verification (CAPTCHA) — verify 1 link in browser, sync session via Vayulyn Extension, then Re-Verify"
                                .to_string(),
                        ),
                    },
                );
            }

            let host_sem = {
                let mut map = host_sems_ref.lock().await;
                Arc::clone(
                    map.entry(host.clone())
                        .or_insert_with(|| Arc::new(Semaphore::new(if is_loopback { 6 } else { 2 }))),
                )
            };
            let _host_permit = host_sem.acquire_owned().await.ok();
            let _permit = sem_ref.acquire_owned().await.ok();

            if !is_loopback && idx > 0 {
                tokio::time::sleep(Duration::from_millis(300)).await;
            }

            // Re-check circuit-breaker right after acquiring slot.
            let tripped_now = captcha_ref
                .lock()
                .await
                .get(&host)
                .copied()
                .is_some_and(|n| n >= 3);
            if tripped_now && resolve_hosters {
                let guess = frag_guess.unwrap_or_else(|| ProbeMetadata::filename_from_url(&u));
                return (
                    idx,
                    VerifiedLink {
                        url: u,
                        online: false,
                        category: FileCategory::from_filename(&guess),
                        filename: guess,
                        content_length: None,
                        supports_range: false,
                        content_type: None,
                        resolved_url: None,
                        was_resolved: false,
                        needs_browser: true,
                        error: Some(
                            "Skipped: host requires browser verification (CAPTCHA) — verify 1 link in browser, sync session via Vayulyn Extension, then Re-Verify"
                                .to_string(),
                        ),
                    },
                );
            }

            let verified = if resolve_hosters {
                let mut attempt_res = tokio::time::timeout(
                    Duration::from_secs(18),
                    resolve_direct_download(&cli, &u, &hdrs),
                )
                .await;

                // One polite retry on HTTP 429 rate-limit during verification.
                if let Ok(Err(crate::error::VayulynError::HttpStatus { status: 429, .. })) =
                    attempt_res
                {
                    tokio::time::sleep(Duration::from_millis(1500)).await;
                    attempt_res = tokio::time::timeout(
                        Duration::from_secs(18),
                        resolve_direct_download(&cli, &u, &hdrs),
                    )
                    .await;
                }

                match attempt_res {
                    Ok(Ok(resolved)) => {
                        captcha_ref.lock().await.remove(&host);
                        let cat = FileCategory::from_filename(&resolved.metadata.filename);
                        VerifiedLink {
                            url: u,
                            online: true,
                            filename: resolved.metadata.filename,
                            content_length: resolved.metadata.content_length,
                            supports_range: resolved.metadata.supports_range,
                            content_type: resolved.metadata.content_type,
                            category: cat,
                            resolved_url: if resolved.was_resolved {
                                Some(resolved.direct_url)
                            } else {
                                None
                            },
                            was_resolved: resolved.was_resolved,
                            needs_browser: false,
                            error: None,
                        }
                    }
                    Ok(Err(err)) => {
                        let msg = err.to_string();
                        let lower = msg.to_ascii_lowercase();
                        let needs_browser = lower.contains("captcha")
                            || lower.contains("browser verification");
                        if needs_browser {
                            let mut map = captcha_ref.lock().await;
                            *map.entry(host.clone()).or_insert(0) += 1;
                        }
                        let guess =
                            frag_guess.unwrap_or_else(|| ProbeMetadata::filename_from_url(&u));
                        VerifiedLink {
                            url: u,
                            online: false,
                            category: FileCategory::from_filename(&guess),
                            filename: guess,
                            content_length: None,
                            supports_range: false,
                            content_type: None,
                            resolved_url: None,
                            was_resolved: false,
                            needs_browser,
                            error: Some(msg),
                        }
                    }
                    Err(_) => {
                        let guess =
                            frag_guess.unwrap_or_else(|| ProbeMetadata::filename_from_url(&u));
                        VerifiedLink {
                            url: u,
                            online: false,
                            category: FileCategory::from_filename(&guess),
                            filename: guess,
                            content_length: None,
                            supports_range: false,
                            content_type: None,
                            resolved_url: None,
                            was_resolved: false,
                            needs_browser: false,
                            error: Some("verification timed out (18s)".to_string()),
                        }
                    }
                }
            } else {
                let clean_u = u.split('#').next().unwrap_or(&u).to_string();
                let probed =
                    tokio::time::timeout(Duration::from_secs(12), probe_url(&cli, &clean_u, &hdrs))
                        .await;

                match probed {
                    Ok(Ok(mut meta)) => {
                        if let Some(frag) = frag_guess {
                            if Path::new(&meta.filename).extension().is_none()
                                || meta.filename == "download.bin"
                            {
                                meta.filename = frag;
                            }
                        }
                        let is_html = is_html_content_type(meta.content_type.as_deref());
                        let cat = FileCategory::from_filename(&meta.filename);
                        VerifiedLink {
                            url: u,
                            online: !is_html,
                            filename: meta.filename,
                            content_length: meta.content_length,
                            supports_range: meta.supports_range,
                            content_type: meta.content_type,
                            category: cat,
                            resolved_url: None,
                            was_resolved: false,
                            needs_browser: false,
                            error: if is_html {
                                Some("HTML landing page — enable Auto-Resolve Hosters".to_string())
                            } else {
                                None
                            },
                        }
                    }
                    Ok(Err(err)) => {
                        let guess =
                            frag_guess.unwrap_or_else(|| ProbeMetadata::filename_from_url(&u));
                        VerifiedLink {
                            url: u,
                            online: false,
                            category: FileCategory::from_filename(&guess),
                            filename: guess,
                            content_length: None,
                            supports_range: false,
                            content_type: None,
                            resolved_url: None,
                            was_resolved: false,
                            needs_browser: false,
                            error: Some(err.to_string()),
                        }
                    }
                    Err(_) => {
                        let guess =
                            frag_guess.unwrap_or_else(|| ProbeMetadata::filename_from_url(&u));
                        VerifiedLink {
                            url: u,
                            online: false,
                            category: FileCategory::from_filename(&guess),
                            filename: guess,
                            content_length: None,
                            supports_range: false,
                            content_type: None,
                            resolved_url: None,
                            was_resolved: false,
                            needs_browser: false,
                            error: Some("verification timed out (12s)".to_string()),
                        }
                    }
                }
            };

            (idx, verified)
        });
    }

    let mut ordered = Vec::with_capacity(url_headers.len());
    while let Some(joined) = set.join_next().await {
        if let Ok(item) = joined {
            ordered.push(item);
        }
    }
    ordered.sort_by_key(|(idx, _)| *idx);
    ordered.into_iter().map(|(_, v)| v).collect()
}

fn extract_verify_host(raw_url: &str) -> String {
    url::Url::parse(raw_url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
        .unwrap_or_default()
}

fn extract_anchor_text_map(html: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let lower = html.to_ascii_lowercase();
    let mut pos = 0;

    while let Some(rel) = lower[pos..].find("<a ") {
        let start = pos + rel;
        let Some(open_end_rel) = lower[start..].find('>') else {
            break;
        };
        let open_end = start + open_end_rel + 1;
        let Some(close_rel) = lower[open_end..].find("</a>") else {
            pos = open_end;
            continue;
        };
        let close_start = open_end + close_rel;
        pos = close_start + 4;

        let tag_orig = &html[start..open_end];
        let tag_lower = &lower[start..open_end];
        if let Some(href_idx) = tag_lower.find("href=") {
            let rest = tag_orig[href_idx + 5..].trim_start();
            let href = if let Some(q) = rest.chars().next().filter(|&c| c == '"' || c == '\'') {
                let after = &rest[1..];
                after.find(q).map(|end| after[..end].trim().to_string())
            } else {
                let end = rest
                    .find(|c: char| c.is_whitespace() || c == '>')
                    .unwrap_or(rest.len());
                Some(rest[..end].trim().to_string())
            };
            if let Some(url) = href {
                let label = html[open_end..close_start].trim();
                if !label.is_empty() && !label.contains('<') {
                    map.insert(url, label.to_string());
                }
            }
        }
    }

    map
}

fn filename_from_anchor_label(label: &str) -> Option<String> {
    let trimmed = label.trim();
    if trimmed.is_empty() || trimmed.len() > 220 || trimmed.contains('/') {
        return None;
    }
    let ext = Path::new(trimmed)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)?;
    if !(2..=6).contains(&ext.len()) || !ext.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    if matches!(ext.as_str(), "html" | "htm" | "php" | "com" | "org" | "net") {
        return None;
    }
    Some(sanitize_filename(trimmed))
}

fn detect_optional_file(filename: &str) -> bool {
    let lower = filename.to_ascii_lowercase();
    lower.contains("optional")
        || lower.contains("selective")
        || lower.contains("bonus")
        || lower.contains("soundtrack")
        || lower.contains("-vo.")
        || lower.contains("_vo.")
        || lower.contains("voiceover")
        || lower.contains("langpack")
}

fn parse_part_number(filename: &str) -> Option<u32> {
    let lower = filename.to_ascii_lowercase();
    if let Some(idx) = lower.rfind("part") {
        let digits: String = lower[idx + 4..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        if !digits.is_empty() {
            return digits.parse::<u32>().ok();
        }
    }
    // Check numeric multi-volume extensions like `.001`, `.042`
    if let Some(ext) = Path::new(&lower).extension().and_then(|e| e.to_str()) {
        if ext.len() == 3 && ext.chars().all(|c| c.is_ascii_digit()) {
            return ext.parse::<u32>().ok();
        }
    }
    None
}

fn is_likely_downloadable(url: &str, filename: &str) -> bool {
    let ext = Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .map_or_default(str::to_ascii_lowercase);

    if !ext.is_empty() && NOISE_EXTENSIONS.contains(&ext.as_str()) {
        return false;
    }
    if matches!(ext.as_str(), "html" | "htm" | "php" | "asp" | "aspx") {
        let lower = url.to_ascii_lowercase();
        return lower.contains("download") || lower.contains("file=") || lower.contains("token=");
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_zero_padded_numeric_and_alpha_patterns() {
        let nums = expand_pattern("https://cdn.example.com/ep_[01..03].mp4");
        assert_eq!(
            nums,
            vec![
                "https://cdn.example.com/ep_01.mp4",
                "https://cdn.example.com/ep_02.mp4",
                "https://cdn.example.com/ep_03.mp4",
            ]
        );

        let alpha = expand_pattern("https://cdn.example.com/part_[a..c].zip");
        assert_eq!(
            alpha,
            vec![
                "https://cdn.example.com/part_a.zip",
                "https://cdn.example.com/part_b.zip",
                "https://cdn.example.com/part_c.zip",
            ]
        );
    }

    #[test]
    fn extracts_links_from_copied_html_and_json_and_flags_noise() {
        let html = r#"
            <link rel="stylesheet" href="https://cdn.site.com/app.css" />
            <a href="https://files.site.com/releases/app_v1.zip?id=1&amp;token=xyz">Download</a>
            <script>const data = {"video": "https:\/\/media.site.com\/clip.mp4"};</script>
            <a href="https://files.site.com/pack_[01..02].7z">Batch</a>
        "#;

        let links = extract_grabbed_links(html);
        assert_eq!(links.len(), 5);
        assert!(!links[0].likely_downloadable);
        assert_eq!(
            links[1].url,
            "https://files.site.com/releases/app_v1.zip?id=1&token=xyz"
        );
        assert!(links[1].likely_downloadable);
        assert_eq!(links[1].category, FileCategory::Archives);
        assert_eq!(links[2].url, "https://media.site.com/clip.mp4");
        assert_eq!(links[2].category, FileCategory::Videos);
        assert_eq!(links[3].url, "https://files.site.com/pack_01.7z");
        assert_eq!(links[4].url, "https://files.site.com/pack_02.7z");
    }

    #[test]
    fn extracts_multipart_hoster_html_with_fragments_optional_and_package_name() {
        let html = r#"
            <div class="su-spoiler-content">
            <a href="https://fuckingfast.co/l17p2ecpnu6f#Crimson_Desert_Enhanced_--_fitgirl-repacks.site_--_.part01.rar" target="_blank">Crimson_Desert_Enhanced_–_fitgirl-repacks.site_–_.part01.rar</a><br>
            <a href="https://fuckingfast.co/sdnfqt25lrkn#Crimson_Desert_Enhanced_--_fitgirl-repacks.site_--_.part02.rar" target="_blank">Crimson_Desert_Enhanced_–_fitgirl-repacks.site_–_.part02.rar</a><br>
            <a href="https://fuckingfast.co/gbpnrbrbtmjz#fg-optional-bonus-soundtrack.bin" target="_blank">fg-optional-bonus-soundtrack.bin</a><br>
            <a href="https://fuckingfast.co/m1a42jtrsj49#fg-optional-japanese-vo.bin" target="_blank">fg-optional-japanese-vo.bin</a><br>
            </div>
        "#;

        let batch = extract_grabbed_batch(html);
        assert_eq!(batch.links.len(), 4);
        assert_eq!(batch.core_count, 2);
        assert_eq!(batch.optional_count, 2);
        assert_eq!(
            batch.suggested_package.as_deref(),
            Some("Crimson_Desert_Enhanced")
        );

        assert_eq!(
            batch.links[0].guessed_filename,
            "Crimson_Desert_Enhanced_--_fitgirl-repacks.site_--_.part01.rar"
        );
        assert_eq!(batch.links[0].category, FileCategory::Archives);
        assert_eq!(batch.links[0].part_number, Some(1));
        assert!(!batch.links[0].is_optional);

        assert_eq!(batch.links[1].part_number, Some(2));
        assert!(batch.links[2].is_optional);
        assert_eq!(
            batch.links[2].guessed_filename,
            "fg-optional-bonus-soundtrack.bin"
        );
        assert!(batch.links[3].is_optional);
    }

    #[test]
    fn extracts_deduplicated_urls_from_messy_clipboard_text() {
        let text = r#"
            Check out https://example.com/a.zip, and also "https://example.com/b_[1..2].iso"
            duplicate: https://example.com/a.zip ftp://ignored.com/x
        "#;
        let urls = extract_and_expand_urls(text);
        assert_eq!(
            urls,
            vec![
                "https://example.com/a.zip",
                "https://example.com/b_1.iso",
                "https://example.com/b_2.iso",
            ]
        );
    }
}
