//! Dynamic In-Half File Segmentation planner.
//!
//! Classic downloaders split a file into fixed chunks before starting, which suffers
//! from tail latency when a single slow socket holds up completion at 95%.
//!
//! Vayulyn adopts IDM's dynamic bisection strategy: whenever a worker finishes early
//! or a new connection slot opens up, the planner finds the active segment with the
//! largest remaining byte range and splits it precisely in half.

/// Minimum remaining bytes required in a segment before splitting it again.
///
/// Splitting segments smaller than 512 KiB generally wastes more time on HTTP
/// request/header overhead than it saves in parallelism.
pub const DEFAULT_MIN_SPLIT_BYTES: u64 = 512 * 1024;

/// Lifecycle state of a byte-range segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SegmentStatus {
    /// Queued and waiting for an available worker.
    Pending,
    /// Currently being streamed by a worker connection.
    Active,
    /// All bytes in `[start, end]` have been written to disk.
    Completed,
}

/// Represents an inclusive byte range `[start, end]` of a target file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub id: u32,
    /// Inclusive starting byte offset.
    pub start: u64,
    /// Inclusive ending byte offset.
    pub end: u64,
    /// Number of bytes already downloaded within this segment.
    pub downloaded: u64,
    pub status: SegmentStatus,
}

impl Segment {
    /// Total number of bytes assigned to this segment.
    #[must_use]
    pub const fn total_bytes(&self) -> u64 {
        (self.end - self.start) + 1
    }

    /// Remaining bytes that still need to be fetched.
    #[must_use]
    pub const fn remaining_bytes(&self) -> u64 {
        self.total_bytes().saturating_sub(self.downloaded)
    }

    /// Absolute byte offset where the next downloaded byte should be written.
    #[must_use]
    pub const fn current_offset(&self) -> u64 {
        self.start + self.downloaded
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
    /// Creates a new planner starting with one segment spanning the entire file.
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
            status: SegmentStatus::Active,
        };

        Some(Self {
            total_size,
            min_split_bytes: min_split_bytes.max(2),
            next_id: 1,
            segments: vec![initial],
        })
    }

    /// Returns an immutable slice of all tracked segments.
    #[must_use]
    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    /// Returns total file size in bytes.
    #[must_use]
    pub const fn total_size(&self) -> u64 {
        self.total_size
    }

    /// Records `bytes` received for a specific segment and marks it completed when finished.
    pub fn record_progress(&mut self, segment_id: u32, bytes: u64) {
        if let Some(seg) = self.segments.iter_mut().find(|s| s.id == segment_id) {
            let max_bytes = seg.total_bytes();
            seg.downloaded = seg.downloaded.saturating_add(bytes).min(max_bytes);
            if seg.downloaded == max_bytes {
                seg.status = SegmentStatus::Completed;
            }
        }
    }

    /// Finds the incomplete segment with the largest remaining byte range and splits
    /// its remaining portion in half, returning the newly created upper-half segment.
    ///
    /// Returns `None` if no segment has enough remaining bytes (`>= min_split_bytes`).
    pub fn split_largest(&mut self) -> Option<Segment> {
        let (target_idx, remaining) = self
            .segments
            .iter()
            .enumerate()
            .filter(|(_, s)| s.status != SegmentStatus::Completed)
            .map(|(idx, s)| (idx, s.remaining_bytes()))
            .max_by_key(|&(_, rem)| rem)?;

        if remaining < self.min_split_bytes {
            return None;
        }

        let target = &mut self.segments[target_idx];
        let split_offset = target.current_offset() + (remaining / 2);
        let old_end = target.end;

        // Shrink the existing segment to cover only the lower half.
        target.end = split_offset - 1;

        // Spawn a new segment for the upper half.
        let new_segment = Segment {
            id: self.next_id,
            start: split_offset,
            end: old_end,
            downloaded: 0,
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

        // Simulate 2 MiB downloaded on segment 0 before a second worker joins.
        planner.record_progress(0, 2 * 1024 * 1024);

        let seg1 = planner
            .split_largest()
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
    fn refuses_split_below_minimum_threshold() {
        let mut planner = SegmentPlanner::new(100_000, DEFAULT_MIN_SPLIT_BYTES)
            .expect("non-zero file size should initialize planner");

        assert!(planner.split_largest().is_none());
    }

    #[test]
    fn zero_size_file_returns_none() {
        assert!(SegmentPlanner::new(0, DEFAULT_MIN_SPLIT_BYTES).is_none());
    }
}
