//! Security-first filename sanitizer.
//!
//! Malicious or misconfigured servers can return dangerous `Content-Disposition`
//! headers such as `../../Windows/System32/evil.dll` or Windows reserved device
//! names like `CON.txt` or `NUL`. This module ensures every output filename is
//! strictly a safe, single-component filename across Windows, Linux, and Android.

/// Default fallback filename when an input name is empty or completely unsafe.
pub const DEFAULT_FALLBACK_FILENAME: &str = "download.bin";

/// Windows reserved DOS device names (case-insensitive, with or without extension).
const WINDOWS_RESERVED_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Sanitizes an untrusted filename into a safe single-segment filename.
///
/// Guarantees:
/// - Strips directory traversal segments (`/` and `\`).
/// - Removes ASCII control characters and illegal cross-platform characters.
/// - Trims leading/trailing whitespace and Windows-illegal trailing dots.
/// - Prefixes Windows reserved device names (`CON`, `NUL`, `COM1`, etc.).
/// - Truncates excessively long names while preserving the extension when possible.
#[must_use]
pub fn sanitize_filename(raw: &str) -> String {
    // 1. Take only the final path component to neutralize path traversal (`../../foo`).
    let last_component = raw
        .rsplit(['/', '\\'])
        .find(|part| !part.is_empty() && *part != "." && *part != "..")
        .unwrap_or("");

    // 2. Replace illegal filesystem characters and strip control chars / null bytes.
    let mut cleaned = String::with_capacity(last_component.len());
    for ch in last_component.chars() {
        if ch.is_control() {
            continue;
        }
        match ch {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => cleaned.push('_'),
            _ => cleaned.push(ch),
        }
    }

    // 3. Trim whitespace and trailing dots/spaces (Windows silently strips trailing dots).
    let trimmed = cleaned
        .trim()
        .trim_end_matches(['.', ' '])
        .trim_start_matches('.');

    if trimmed.is_empty() {
        return DEFAULT_FALLBACK_FILENAME.to_string();
    }

    // 4. Neutralize Windows reserved device names (e.g., `CON`, `NUL.txt`, `aux.mp4`).
    let stem = trimmed
        .split('.')
        .next()
        .unwrap_or(trimmed)
        .to_ascii_uppercase();

    let safe = if WINDOWS_RESERVED_NAMES.contains(&stem.as_str()) {
        format!("_{trimmed}")
    } else {
        trimmed.to_string()
    };

    // 5. Enforce a safe filename length budget (200 chars leaves room for directory paths).
    truncate_preserving_extension(&safe, 200)
}

fn truncate_preserving_extension(name: &str, max_chars: usize) -> String {
    if name.chars().count() <= max_chars {
        return name.to_string();
    }

    if let Some((stem, ext)) = name.rsplit_once('.') {
        let ext_len = ext.chars().count();
        if !ext.is_empty() && ext_len <= 16 && max_chars > ext_len + 1 {
            let stem_budget = max_chars - ext_len - 1;
            let truncated_stem: String = stem.chars().take(stem_budget).collect();
            return format!("{truncated_stem}.{ext}");
        }
    }

    name.chars().take(max_chars).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutralizes_path_traversal() {
        assert_eq!(
            sanitize_filename("../../Windows/System32/payload.exe"),
            "payload.exe"
        );
        assert_eq!(sanitize_filename("..\\..\\secret.txt"), "secret.txt");
    }

    #[test]
    fn handles_windows_reserved_names() {
        assert_eq!(sanitize_filename("CON"), "_CON");
        assert_eq!(sanitize_filename("nul.txt"), "_nul.txt");
        assert_eq!(sanitize_filename("Com1.zip"), "_Com1.zip");
    }

    #[test]
    fn strips_illegal_characters_and_trailing_dots() {
        assert_eq!(
            sanitize_filename("report: Q4*final?.pdf... "),
            "report_ Q4_final_.pdf"
        );
    }

    #[test]
    fn falls_back_on_empty_or_dots() {
        assert_eq!(sanitize_filename(""), DEFAULT_FALLBACK_FILENAME);
        assert_eq!(sanitize_filename("..."), DEFAULT_FALLBACK_FILENAME);
        assert_eq!(sanitize_filename("../.."), DEFAULT_FALLBACK_FILENAME);
    }
}
