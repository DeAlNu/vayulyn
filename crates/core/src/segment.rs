//! Dynamic In-Half File Segmentation planner.
//!
//! Classic downloaders split a file into fixed chunks before starting, which suffers
//! from tail latency when a single slow socket holds up completion at 95%.
//!
//! Vayulyn adopts IDM's dynamic bisection strategy: whenever a worker finishes early
//! or a new connection slot opens up, the planner finds the active segment with the
//! largest remaining byte range and splits it precisely in half.

use serde::{Deserialize, Serialize};

/// Minimum remaining bytes required in a segment before splitting it again.
///
/// Splitting segments smaller than 512 KiB generally wastes more time on HTTP
/// request/header overhead than it saves in parallelism.
pub const DEFAULT_MIN_SPLIT_BYTES: u64 = 512 * 1024;

/// Lifecycle state of a byte-range segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SegmentStatus {
    /// Queued and waiting for an available worker.
    Pending,
    /// Currently being streamed by a worker connection.
    Active,
    /// All bytes in `[start, end]` have been written to disk.
    Completed,
}

/// Represents an inclusive byte range `[start, end]` of a target file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Segment {
    pub id: u32,
    /// Inclusive starting byte offset.
    pub start: u64,
    /// Inclusive ending byte offset.
    pub end: u64,
    /// Number of bytes durably written to disk within this segment.
    pub downloaded: u64,
    /// Bytes currently reserved for an in-flight disk write (never persisted).
    #[serde(skip)]
    pub in_flight: u64,
    pub status: SegmentStatus,
}

impl Segment {
    /// Total number of bytes assigned to this segment.
    #[must_use]
    pub const fn total_bytes(&self) -> u64 {
        (self.end - self.start) + 1
    }

    /// Remaining bytes that have not yet been durably written.
    #[must_use]
    pub const fn remaining_bytes(&self) -> u64 {
        self.total_bytes().saturating_sub(self.downloaded)
    }

    /// Remaining bytes that are neither written nor currently reserved for writing.
    #[must_use]
    pub const fn remaining_unreserved(&self) -> u64 {
        self.total_bytes()
            .saturating_sub(self.downloaded.saturating_add(self.in_flight))
    }

    /// Absolute byte offset where the next downloaded byte should be written.
    #[must_use]
    pub const fn current_offset(&self) -> u64 {
        self.start + self.downloaded
    }

    /// Absolute byte offset past both written and in-flight reserved bytes.
    #[must_use]
    pub const fn next_write_offset(&self) -> u64 {
        self.start + self.downloaded + self.in_flight
    }
}

/// Coordinates dynamic in-half bisection across all segments of a single download.
#[derive(Debug, Clone)]
pub struct SegmentPlanner {
    total_size: u64,
    min_split_bytes: u64,
    next_id: u32,
    segments: Vec<Segment>,
}

impl SegmentPlanner {
    /// Creates a new planner starting with one pending segment spanning the entire file.
    ///
    /// Returns `None` if `total_size == 0` (nothing to segment).
    #[must_use]
    pub fn new(total_size: u64, min_split_bytes: u64) -> Option<Self> {
        if total_size == 0 {
            return None;
        }

        let initial = Segment {
            id: 0,
            start: 0,
            end: total_size - 1,
            downloaded: 0,
            in_flight: 0,
            status: SegmentStatus::Pending,
        };

        Some(Self {
            total_size,
            min_split_bytes: min_split_bytes.max(2),
            next_id: 1,
            segments: vec![initial],
        })
    }

    /// Restores a planner from persisted segments loaded out of SQLite WAL.
    ///
    /// Any segments that were `Active` prior to a pause or crash are automatically
    /// reset to `Pending` so workers can safely resume them.
    #[must_use]
    pub fn from_saved(
        total_size: u64,
        min_split_bytes: u64,
        mut saved_segments: Vec<Segment>,
    ) -> Option<Self> {
        if total_size == 0 || saved_segments.is_empty() {
            return Self::new(total_size, min_split_bytes);
        }

        let mut max_id = 0u32;
        for seg in &mut saved_segments {
            max_id = max_id.max(seg.id);
            seg.in_flight = 0;
            if seg.downloaded >= seg.total_bytes() {
                seg.downloaded = seg.total_bytes();
                seg.status = SegmentStatus::Completed;
            } else if seg.status == SegmentStatus::Active {
                seg.status = SegmentStatus::Pending;
            }
        }

        Some(Self {
            total_size,
            min_split_bytes: min_split_bytes.max(2),
            next_id: max_id.saturating_add(1),
            segments: saved_segments,
        })
    }

    /// Returns an immutable slice of all tracked segments.
    #[must_use]
    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    /// Looks up a single segment by ID.
    #[must_use]
    pub fn get(&self, segment_id: u32) -> Option<&Segment> {
        self.segments.iter().find(|s| s.id == segment_id)
    }

    /// Returns total file size in bytes.
    #[must_use]
    pub const fn total_size(&self) -> u64 {
        self.total_size
    }

    /// Marks an active segment back as pending (e.g., on pause or transient worker error).
    pub fn release_segment(&mut self, segment_id: u32) {
        if let Some(seg) = self.segments.iter_mut().find(|s| s.id == segment_id) {
            if seg.status == SegmentStatus::Active {
                seg.status = if seg.downloaded >= seg.total_bytes() {
                    SegmentStatus::Completed
                } else {
                    SegmentStatus::Pending
                };
            }
        }
    }

    /// Claims the next `Pending` segment if one exists, otherwise dynamically splits
    /// the largest incomplete segment in half (work stealing).
    pub fn claim_or_split(&mut self) -> Option<Segment> {
        if let Some(pending) = self
            .segments
            .iter_mut()
            .find(|s| s.status == SegmentStatus::Pending && s.remaining_bytes() > 0)
        {
            pending.status = SegmentStatus::Active;
            return Some(pending.clone());
        }

        self.split_largest()
    }

    /// Reserves up to `requested` bytes for an in-flight disk write, returning
    /// `(write_offset, reserved_len)` guaranteed never to overlap with a dynamic split.
    pub fn reserve_write(&mut self, segment_id: u32, requested: u64) -> Option<(u64, u64)> {
        let seg = self.segments.iter_mut().find(|s| s.id == segment_id)?;
        let avail = seg.remaining_unreserved();
        let take = requested.min(avail);
        if take == 0 {
            return None;
        }
        let offset = seg.next_write_offset();
        seg.in_flight += take;
        Some((offset, take))
    }

    /// Commits a previously reserved write after `PartFileWriter::write_all_at` succeeds.
    pub fn commit_write(&mut self, segment_id: u32, written: u64) {
        if let Some(seg) = self.segments.iter_mut().find(|s| s.id == segment_id) {
            seg.in_flight = seg.in_flight.saturating_sub(written);
            let max_bytes = seg.total_bytes();
            seg.downloaded = seg.downloaded.saturating_add(written).min(max_bytes);
            if seg.downloaded >= max_bytes {
                seg.status = SegmentStatus::Completed;
            }
        }
    }

    /// Rolls back an in-flight reservation if the disk write fails.
    pub fn rollback_write(&mut self, segment_id: u32, len: u64) {
        if let Some(seg) = self.segments.iter_mut().find(|s| s.id == segment_id) {
            seg.in_flight = seg.in_flight.saturating_sub(len);
        }
    }

    /// Records `bytes` received for a specific segment and marks it completed when finished.
    ///
    /// Returns the actual clamped number of bytes accepted.
    pub fn record_progress(&mut self, segment_id: u32, bytes: u64) -> u64 {
        if let Some(seg) = self.segments.iter_mut().find(|s| s.id == segment_id) {
            let max_bytes = seg.total_bytes();
            let prev = seg.downloaded;
            seg.downloaded = seg.downloaded.saturating_add(bytes).min(max_bytes);
            if seg.downloaded >= max_bytes {
                seg.status = SegmentStatus::Completed;
            }
            return seg.downloaded - prev;
        }
        0
    }

    /// Finds the incomplete segment with the largest remaining unreserved byte range and
    /// splits that unreserved portion in half, returning the newly created upper-half segment.
    ///
    /// Returns `None` if no segment has enough remaining unreserved bytes (`>= min_split_bytes`).
    pub fn split_largest(&mut self) -> Option<Segment> {
        let (target_idx, remaining) = self
            .segments
            .iter()
            .enumerate()
            .filter(|(_, s)| s.status != SegmentStatus::Completed)
            .map(|(idx, s)| (idx, s.remaining_unreserved()))
            .max_by_key(|&(_, rem)| rem)?;

        if remaining < self.min_split_bytes {
            return None;
        }

        let target = &mut self.segments[target_idx];
        let split_offset = target.next_write_offset() + (remaining / 2);
        let old_end = target.end;

        // Shrink the existing segment to cover only the lower half.
        target.end = split_offset - 1;

        // Spawn a new segment for the upper half.
        let new_segment = Segment {
            id: self.next_id,
            start: split_offset,
            end: old_end,
            downloaded: 0,
            in_flight: 0,
            status: SegmentStatus::Active,
        };
        self.next_id += 1;
        self.segments.push(new_segment.clone());

        Some(new_segment)
    }

    /// Total bytes downloaded across all segments.
    #[must_use]
    pub fn total_downloaded(&self) -> u64 {
        self.segments.iter().map(|s| s.downloaded).sum()
    }

    /// Number of currently active segments.
    #[must_use]
    pub fn active_count(&self) -> usize {
        self.segments
            .iter()
            .filter(|s| s.status == SegmentStatus::Active)
            .count()
    }

    /// Returns `true` when every segment has been fully downloaded.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.segments
            .iter()
            .all(|s| s.status == SegmentStatus::Completed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_single_file_dynamically_in_half() {
        let mut planner = SegmentPlanner::new(10 * 1024 * 1024, DEFAULT_MIN_SPLIT_BYTES)
            .expect("non-zero file size should initialize planner");

        let first = planner.claim_or_split().expect("claim initial segment");
        assert_eq!(first.id, 0);

        // Simulate 2 MiB downloaded on segment 0 before a second worker joins.
        planner.record_progress(0, 2 * 1024 * 1024);

        let seg1 = planner
            .claim_or_split()
            .expect("remaining 8 MiB should be splittable");

        let seg0 = &planner.segments()[0];
        assert_eq!(seg0.start, 0);
        assert_eq!(seg0.end, (6 * 1024 * 1024) - 1);
        assert_eq!(seg1.start, 6 * 1024 * 1024);
        assert_eq!(seg1.end, (10 * 1024 * 1024) - 1);

        // Total byte coverage must remain exact with zero gaps or overlaps.
        let total_covered: u64 = planner.segments().iter().map(Segment::total_bytes).sum();
        assert_eq!(total_covered, 10 * 1024 * 1024);
    }

    #[test]
    fn restores_active_segments_as_pending_after_crash() {
        let saved = vec![
            Segment {
                id: 0,
                start: 0,
                end: 999,
                downloaded: 1000,
                in_flight: 0,
                status: SegmentStatus::Completed,
            },
            Segment {
                id: 1,
                start: 1000,
                end: 1999,
                downloaded: 250,
                in_flight: 0,
                status: SegmentStatus::Active,
            },
        ];

        let mut planner =
            SegmentPlanner::from_saved(2000, 128, saved).expect("restore should succeed");
        assert_eq!(planner.segments()[1].status, SegmentStatus::Pending);
        let claimed = planner
            .claim_or_split()
            .expect("should claim pending seg 1");
        assert_eq!(claimed.id, 1);
        assert_eq!(claimed.current_offset(), 1250);
    }

    #[test]
    fn refuses_split_below_minimum_threshold() {
        let mut planner = SegmentPlanner::new(100_000, DEFAULT_MIN_SPLIT_BYTES)
            .expect("non-zero file size should initialize planner");
        let _ = planner.claim_or_split();
        assert!(planner.claim_or_split().is_none());
    }

    #[test]
    fn zero_size_file_returns_none() {
        assert!(SegmentPlanner::new(0, DEFAULT_MIN_SPLIT_BYTES).is_none());
    }
}
