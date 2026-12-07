//! Zero-Assembly Pre-Allocated Random-Access Disk Writer.
//!
//! Instead of writing dozens of temporary part-files and stitching them together at
//! 99% (which causes disk freezes and doubles SSD write wear), Vayulyn pre-allocates
//! a single `<target>.vayulyn.part` file directly in the destination directory and
//! writes each worker's bytes straight to its exact byte offset.
//!
//! Once 100% of bytes are written and flushed (`sync_all`), the `.vayulyn.part` file
//! is atomically renamed to the final destination path.

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::error::{Result, VayulynError};

/// Thread-safe random-access writer backed by a single OS file handle.
///
/// Uses safe OS positional write APIs (`seek_write` on Windows, `write_at` on Unix)
/// so multiple workers can write disjoint byte ranges concurrently without seeking
/// a shared cursor or using `unsafe` code.
#[derive(Debug, Clone)]
pub struct PartFileWriter {
    file: Arc<File>,
    part_path: PathBuf,
}

impl PartFileWriter {
    /// Creates or opens `part_path` in read-write mode, ensuring parent directories exist.
    ///
    /// If `expected_size` is `Some(len)` and `preallocate` is `true`, the file length
    /// is pre-allocated up front to prevent filesystem fragmentation.
    pub fn open(
        part_path: impl AsRef<Path>,
        expected_size: Option<u64>,
        preallocate: bool,
    ) -> Result<Self> {
        let path = part_path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }

        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&path)?;

        if preallocate {
            if let Some(size) = expected_size {
                if file.metadata()?.len() != size {
                    file.set_len(size)?;
                }
            }
        }

        Ok(Self {
            file: Arc::new(file),
            part_path: path,
        })
    }

    /// Returns the `.vayulyn.part` path on disk.
    #[must_use]
    pub fn part_path(&self) -> &Path {
        &self.part_path
    }

    /// Writes `data` completely at exact byte `offset` on a blocking thread pool.
    pub async fn write_all_at(&self, offset: u64, data: Vec<u8>) -> Result<()> {
        if data.is_empty() {
            return Ok(());
        }
        let file = Arc::clone(&self.file);
        tokio::task::spawn_blocking(move || write_all_at_sync(&file, offset, &data))
            .await
            .map_err(|err| VayulynError::Io(std::io::Error::other(err)))?
    }

    /// Truncates the part file to `size` bytes (used for unknown-length streams or clean restart).
    pub async fn set_len(&self, size: u64) -> Result<()> {
        let file = Arc::clone(&self.file);
        tokio::task::spawn_blocking(move || file.set_len(size).map_err(VayulynError::from))
            .await
            .map_err(|err| VayulynError::Io(std::io::Error::other(err)))?
    }

    /// Flushes OS buffers to durable storage before finalizing.
    pub async fn sync_all(&self) -> Result<()> {
        let file = Arc::clone(&self.file);
        tokio::task::spawn_blocking(move || file.sync_all().map_err(VayulynError::from))
            .await
            .map_err(|err| VayulynError::Io(std::io::Error::other(err)))?
    }
}

/// Atomically renames `part_path` to `final_path` after ensuring all handles are dropped.
pub async fn finalize_part_file(part_path: PathBuf, final_path: PathBuf) -> Result<PathBuf> {
    tokio::task::spawn_blocking(move || {
        let target = resolve_non_colliding_path(&final_path);
        if let Some(parent) = target.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        std::fs::rename(&part_path, &target)?;
        Ok(target)
    })
    .await
    .map_err(|err| VayulynError::Io(std::io::Error::other(err)))?
}

/// Derives the `.vayulyn.part` companion path for a download ID inside `save_dir`.
#[must_use]
pub fn part_file_path(save_dir: &Path, filename: &str, download_id: &str) -> PathBuf {
    let short_id = &download_id[..download_id.len().min(8)];
    save_dir.join(format!("{filename}.{short_id}.vayulyn.part"))
}

/// Returns `desired` if it does not exist, otherwise appends ` (1)`, ` (2)`, etc.
#[must_use]
pub fn resolve_non_colliding_path(desired: &Path) -> PathBuf {
    if !desired.exists() {
        return desired.to_path_buf();
    }

    let parent = desired.parent().unwrap_or_else(|| Path::new(""));
    let stem = desired
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("download");
    let ext = desired.extension().and_then(|e| e.to_str());

    for idx in 1..10_000_u32 {
        let candidate_name = match ext {
            Some(e) if !e.is_empty() => format!("{stem} ({idx}).{e}"),
            _ => format!("{stem} ({idx})"),
        };
        let candidate = parent.join(candidate_name);
        if !candidate.exists() {
            return candidate;
        }
    }

    desired.to_path_buf()
}

fn write_all_at_sync(file: &File, mut offset: u64, mut slice: &[u8]) -> Result<()> {
    while !slice.is_empty() {
        let written = platform_write_at(file, slice, offset)?;
        if written == 0 {
            return Err(VayulynError::Io(std::io::Error::new(
                std::io::ErrorKind::WriteZero,
                "failed to write byte chunk to part file",
            )));
        }
        slice = &slice[written..];
        offset += written as u64;
    }
    Ok(())
}

#[cfg(windows)]
fn platform_write_at(file: &File, buf: &[u8], offset: u64) -> std::io::Result<usize> {
    use std::os::windows::fs::FileExt;
    file.seek_write(buf, offset)
}

#[cfg(unix)]
fn platform_write_at(file: &File, buf: &[u8], offset: u64) -> std::io::Result<usize> {
    use std::os::unix::fs::FileExt;
    file.write_at(buf, offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn writes_out_of_order_chunks_and_finalizes_atomically() {
        let dir = std::env::temp_dir().join(format!("vayulyn-io-{}", uuid::Uuid::new_v4()));
        let part = part_file_path(&dir, "payload.bin", "12345678-abcd");
        let final_dest = dir.join("payload.bin");

        let writer = PartFileWriter::open(&part, Some(12), true).expect("open part file");
        // Write second half first, then first half (simulating parallel workers).
        writer
            .write_all_at(6, b"WORLD!".to_vec())
            .await
            .expect("write upper half");
        writer
            .write_all_at(0, b"HELLO ".to_vec())
            .await
            .expect("write lower half");
        writer.sync_all().await.expect("sync");
        drop(writer);

        let saved = finalize_part_file(part.clone(), final_dest)
            .await
            .expect("atomic rename");
        assert!(!part.exists());
        assert_eq!(std::fs::read(&saved).expect("read final"), b"HELLO WORLD!");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
