//! `vayulyn-core` — Shared, memory-safe download engine for Vayulyn.
//!
//! This crate contains zero UI or OS-driver dependencies so the exact same engine
//! powers Windows Desktop, Android, Linux, and CLI targets.

pub mod batch;
pub mod checksum;
pub mod config;
pub mod dash;
pub mod engine;
pub mod error;
pub mod hls;
pub mod hooks;
pub mod io;
pub mod mirror;
pub mod probe;
pub mod resolver;
pub mod sanitizer;
pub mod segment;
pub mod store;
pub mod throttle;

pub use checksum::{compute_file_checksum, verify_file_checksum};
pub use config::{
    validate_proxy_url, ChecksumAlgorithm, DownloadRequest, DuplicatePolicy, EngineConfig,
    ExpectedChecksum,
};
pub use engine::{DomainSession, DownloadEngine, DownloadEvent, DownloadProgress};
pub use error::{is_transient_error_message, Result, VayulynError};
pub use hooks::{check_internet_connectivity, WakeLockGuard};
pub use io::{
    check_disk_space_for_file, ensure_writable_directory, query_disk_space, query_disk_space_async,
    DiskSpaceInfo,
};
pub use probe::ProbeMetadata;
pub use sanitizer::sanitize_filename;
pub use segment::{Segment, SegmentPlanner, SegmentStatus, DEFAULT_MIN_SPLIT_BYTES};
pub use store::{DownloadRecord, DownloadStatus, StateStore};
