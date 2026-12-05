//! `vayulyn-core` — Shared, memory-safe download engine for Vayulyn.
//!
//! This crate intentionally contains zero UI or OS-driver dependencies so the exact
//! same engine can power Windows Desktop, Android, Linux, and CLI targets.

pub mod probe;
pub mod sanitizer;
pub mod segment;

pub use probe::ProbeMetadata;
pub use sanitizer::sanitize_filename;
pub use segment::{Segment, SegmentPlanner, SegmentStatus, DEFAULT_MIN_SPLIT_BYTES};
