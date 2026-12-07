//! JDownloader-Pro Grade HTML/JSON/Markdown Deep `LinkGrabber`, Batch Pattern Expander,
//! and Concurrent Live Link Verifier.
//!
//! Capabilities:
//! - Extracts links from raw HTML (`href="..."`, `src="..."`, `data-url="..."`), JSON
//!   escaped URLs (`https:\/\/...`), Markdown links, and unstructured clipboard text.
//! - Expands IDM-style numeric (`[01..10]`) and alphabetic (`[a..e]`) patterns.
//! - Classifies every link by category & downloadability score, filtering out web noise
//!   (`.css`, `.js`, favicon, trackers) unless requested.
//! - Concurrently probes candidate URLs (`verify_batch_urls`) to report Online/Expired/Error
//!   status, resolved filename, byte size, and multi-segment range capability before downloading.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use reqwest::Client;
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::hooks::FileCategory;
use crate::probe::{probe_url, ProbeMetadata};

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
}

/// Live network verification result for a single candidate link.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifiedLink {
    pub url: String,
    pub online: bool,
    pub filename: String,
    pub content_length: Option<u64>,
    pub supports_range: bool,
    pub content_type: Option<String>,
    pub category: FileCategory,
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
    // Normalize common HTML entities and JSON-escaped slashes so links inside copied HTML/JSON work cleanly.
    let normalized = raw_input
        .replace("&amp;", "&")
        .replace("&#38;", "&")
        .replace("\\/", "/");

    let mut seen = BTreeSet::new();
    let mut results = Vec::new();

    // Scan for every `http://` or `https://` substring regardless of surrounding HTML attributes (`href="..."`, etc.).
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
                let guessed_filename = ProbeMetadata::filename_from_url(&expanded);
                let category = FileCategory::from_filename(&guessed_filename);
                let likely_downloadable = is_likely_downloadable(&expanded, &guessed_filename);
                results.push(GrabbedLink {
                    url: expanded,
                    guessed_filename,
                    category,
                    likely_downloadable,
                });
            }
        }
    }

    results
}

/// Convenience helper returning only the deduplicated URL strings.
#[must_use]
pub fn extract_and_expand_urls(raw_text: &str) -> Vec<String> {
    extract_grabbed_links(raw_text)
        .into_iter()
        .map(|g| g.url)
        .collect()
}

/// Concurrently probes up to `max_concurrency` candidate URLs to verify reachability,
/// actual filenames, file sizes, and multi-segment support before queuing downloads.
pub async fn verify_batch_urls(
    client: &Client,
    urls: &[String],
    headers: &BTreeMap<String, String>,
    max_concurrency: usize,
) -> Vec<VerifiedLink> {
    let sem = std::sync::Arc::new(Semaphore::new(max_concurrency.max(1)));
    let mut set = JoinSet::new();

    for (idx, url) in urls.iter().enumerate() {
        let cli = client.clone();
        let u = url.clone();
        let hdrs = headers.clone();
        let sem_ref = std::sync::Arc::clone(&sem);

        set.spawn(async move {
            let _permit = sem_ref.acquire_owned().await.ok();
            let probed =
                tokio::time::timeout(Duration::from_secs(12), probe_url(&cli, &u, &hdrs)).await;

            let verified = match probed {
                Ok(Ok(meta)) => {
                    let cat = FileCategory::from_filename(&meta.filename);
                    VerifiedLink {
                        url: u,
                        online: true,
                        filename: meta.filename,
                        content_length: meta.content_length,
                        supports_range: meta.supports_range,
                        content_type: meta.content_type,
                        category: cat,
                        error: None,
                    }
                }
                Ok(Err(err)) => {
                    let guess = ProbeMetadata::filename_from_url(&u);
                    VerifiedLink {
                        url: u,
                        online: false,
                        category: FileCategory::from_filename(&guess),
                        filename: guess,
                        content_length: None,
                        supports_range: false,
                        content_type: None,
                        error: Some(err.to_string()),
                    }
                }
                Err(_) => {
                    let guess = ProbeMetadata::filename_from_url(&u);
                    VerifiedLink {
                        url: u,
                        online: false,
                        category: FileCategory::from_filename(&guess),
                        filename: guess,
                        content_length: None,
                        supports_range: false,
                        content_type: None,
                        error: Some("verification timed out (12s)".to_string()),
                    }
                }
            };

            (idx, verified)
        });
    }

    let mut ordered = Vec::with_capacity(urls.len());
    while let Some(joined) = set.join_next().await {
        if let Ok(item) = joined {
            ordered.push(item);
        }
    }
    ordered.sort_by_key(|(idx, _)| *idx);
    ordered.into_iter().map(|(_, v)| v).collect()
}

fn is_likely_downloadable(url: &str, filename: &str) -> bool {
    let ext = std::path::Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .map_or_default(str::to_ascii_lowercase);

    if !ext.is_empty() && NOISE_EXTENSIONS.contains(&ext.as_str()) {
        return false;
    }
    if matches!(ext.as_str(), "html" | "htm" | "php" | "asp" | "aspx") {
        // Still allow common file-download query routes like `download.php?file=...`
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
        assert!(!links[0].likely_downloadable); // app.css flagged as web noise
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
