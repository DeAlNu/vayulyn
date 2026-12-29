//! Structured error types for `vayulyn-core`.

use thiserror::Error;

/// Unified error type returned by Vayulyn core engine operations.
#[derive(Debug, Error)]
pub enum VayulynError {
    #[error("invalid URL '{url}': {reason}")]
    InvalidUrl { url: String, reason: String },

    #[error("network request failed: {0}")]
    Network(#[from] reqwest::Error),

    #[error("HTTP error {status} for {url}")]
    HttpStatus { status: u16, url: String },

    #[error("download link expired or unauthorized (HTTP {status}) — refresh link to resume")]
    LinkExpired { status: u16, url: String },

    #[error(
        "remote file changed before resume (expected ETag/validator '{expected}', got '{actual}')"
    )]
    RemoteFileChanged { expected: String, actual: String },

    #[error("filesystem I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("state store error: {0}")]
    Database(#[from] rusqlite::Error),

    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),

    #[error("checksum mismatch ({algorithm}): expected {expected}, got {actual}")]
    ChecksumMismatch {
        algorithm: String,
        expected: String,
        actual: String,
    },

    #[error("download '{0}' not found")]
    NotFound(String),

    #[error("download paused by user")]
    Paused,

    #[error("download cancelled by user")]
    Cancelled,

    #[error("download retries exhausted after {attempts} attempts: {last_error}")]
    RetriesExhausted { attempts: u32, last_error: String },

    #[error("insufficient disk space on '{path}': need {required_bytes} bytes, only {available_bytes} bytes available")]
    InsufficientDiskSpace {
        required_bytes: u64,
        available_bytes: u64,
        path: String,
    },

    #[error("invalid destination '{path}': {reason}")]
    InvalidDestination { path: String, reason: String },

    #[error("connection stalled with no progress for {seconds}s")]
    Stalled { seconds: u64 },

    #[error("server ignored byte-range request; falling back to single-stream")]
    RangeNotSupported,

    #[error(
        "server returned an HTML page instead of binary file data for {url} (session expired or verification required)"
    )]
    UnexpectedHtmlResponse { url: String },

    #[error("downloaded file size mismatch: expected {expected} bytes, got {actual} bytes")]
    TruncatedFile { expected: u64, actual: u64 },
}

impl VayulynError {
    /// Returns `true` for transient network/server errors suitable for automatic retry
    /// once connectivity returns (never retries permanent user/data/disk errors).
    #[must_use]
    pub fn is_transient_network_error(&self) -> bool {
        match self {
            Self::Network(_) | Self::Stalled { .. } | Self::RetriesExhausted { .. } => true,
            Self::HttpStatus { status, .. } => *status == 408 || *status == 429 || *status >= 500,
            _ => false,
        }
    }
}

/// Classifies a persisted error message string as a transient network error suitable
/// for automatic reconnect resume.
#[must_use]
pub fn is_transient_error_message(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    let permanent_markers = [
        "insufficient disk space",
        "invalid destination",
        "checksum mismatch",
        "remote file changed",
        "invalid url",
        "captcha",
        "browser verification",
        "html page instead of binary",
        "link expired",
        "unauthorized",
        "http error 400",
        "http error 401",
        "http error 403",
        "http error 404",
        "http error 410",
        "http error 451",
    ];
    if permanent_markers.iter().any(|m| lower.contains(m)) {
        return false;
    }

    let transient_markers = [
        "network request failed",
        "connection stalled",
        "retries exhausted",
        "timed out",
        "timeout",
        "connection reset",
        "connection refused",
        "connection aborted",
        "broken pipe",
        "unexpected eof",
        "premature eof",
        "dns",
        "lookup address",
        "failed to resolve",
        "unreachable",
        "no route to host",
        "network is down",
        "http error 408",
        "http error 429",
        "http error 500",
        "http error 502",
        "http error 503",
        "http error 504",
        "error sending request",
        "error reading a body",
    ];
    transient_markers.iter().any(|m| lower.contains(m))
}

/// Convenience result alias used across `vayulyn-core`.
pub type Result<T> = std::result::Result<T, VayulynError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_transient_vs_permanent_error_messages() {
        assert!(is_transient_error_message(
            "download retries exhausted after 6 attempts: connection reset by peer"
        ));
        assert!(is_transient_error_message(
            "network request failed: operation timed out"
        ));
        assert!(is_transient_error_message(
            "HTTP error 503 for https://example.com/a.bin"
        ));
        assert!(is_transient_error_message(
            "connection stalled with no progress for 30s"
        ));

        assert!(!is_transient_error_message(
            "insufficient disk space on 'D:\\': need 500 bytes, only 10 bytes available"
        ));
        assert!(!is_transient_error_message(
            "checksum mismatch (sha256): expected aaa, got bbb"
        ));
        assert!(!is_transient_error_message(
            "download link expired or unauthorized (HTTP 403)"
        ));
        assert!(!is_transient_error_message(
            "HTTP error 404 for https://example.com/missing.bin"
        ));
    }
}
