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
}

/// Convenience result alias used across `vayulyn-core`.
pub type Result<T> = std::result::Result<T, VayulynError>;
