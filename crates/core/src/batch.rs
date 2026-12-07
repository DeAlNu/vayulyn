//! Batch URL Pattern Expander (IDM-style) & Smart Link Grabber (JDownloader-style).
//!
//! Supports:
//! - Numeric range patterns: `https://example.com/part_[01..05].zip` (preserves zero-padding!)
//! - Alphabetic range patterns: `https://example.com/vol_[a..d].pdf`
//! - Multi-line text / clipboard scraping: extracts deduplicated HTTP(S) URLs cleanly.

use std::collections::BTreeSet;

/// Maximum URLs generated from a single batch pattern to prevent accidental overload.
pub const MAX_BATCH_EXPANSION: usize = 500;

/// Expands numeric `[01..10]` or alphabetic `[a..f]` patterns in a URL template.
///
/// If no valid range bracket is present, returns a single-element vector with the trimmed URL.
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

    // Numeric range: e.g., [01..12] or [1..5]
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

    // Single-letter ASCII alphabetic range: e.g., [a..e] or [A..D]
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

/// Extracts all unique valid `http://` and `https://` URLs from arbitrary pasted text
/// or clipboard content, expanding any batch `[start..end]` patterns found.
#[must_use]
pub fn extract_and_expand_urls(raw_text: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut ordered = Vec::new();

    for token in raw_text.split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>'))
    {
        let cleaned = token.trim_end_matches([',', ';', ')']);
        if cleaned.starts_with("http://") || cleaned.starts_with("https://") {
            for expanded in expand_pattern(cleaned) {
                if url::Url::parse(&expanded).is_ok() && seen.insert(expanded.clone()) {
                    ordered.push(expanded);
                }
            }
        }
    }

    ordered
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
