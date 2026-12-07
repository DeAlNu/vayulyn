//! Post-download automation hooks & optional external sidecar adapters (`FFmpeg`, `yt-dlp`).

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::error::{Result, VayulynError};
use crate::io::resolve_non_colliding_path;

/// High-level file category used for automatic post-download folder organization.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileCategory {
    Videos,
    Audio,
    Archives,
    Programs,
    Documents,
    Images,
    Other,
}

impl FileCategory {
    /// Classifies a filename based on its file extension.
    #[must_use]
    pub fn from_filename(filename: &str) -> Self {
        let ext = Path::new(filename)
            .extension()
            .and_then(|e| e.to_str())
            .map_or_default(str::to_ascii_lowercase);

        match ext.as_str() {
            "mp4" | "mkv" | "webm" | "mov" | "avi" | "ts" | "m4v" | "flv" => Self::Videos,
            "mp3" | "flac" | "wav" | "ogg" | "m4a" | "aac" | "opus" => Self::Audio,
            "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "zst" => Self::Archives,
            "exe" | "msi" | "apk" | "appimage" | "deb" | "rpm" | "iso" | "dmg" => Self::Programs,
            "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "epub" | "txt" | "md"
            | "csv" => Self::Documents,
            "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "avif" | "ico" => Self::Images,
            _ => Self::Other,
        }
    }

    /// Subfolder name for auto-sorted downloads.
    #[must_use]
    pub const fn folder_name(self) -> &'static str {
        match self {
            Self::Videos => "Videos",
            Self::Audio => "Audio",
            Self::Archives => "Archives",
            Self::Programs => "Programs",
            Self::Documents => "Documents",
            Self::Images => "Images",
            Self::Other => "Other",
        }
    }
}

/// Moves a completed download into its category subfolder (`<base_dir>/<Category>/<file>`).
pub fn auto_sort_file(file_path: &Path, base_dir: &Path) -> Result<PathBuf> {
    let fname = file_path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| VayulynError::Io(std::io::Error::other("invalid file path")))?;

    let category = FileCategory::from_filename(fname);
    let target_dir = base_dir.join(category.folder_name());
    std::fs::create_dir_all(&target_dir)?;

    let desired = target_dir.join(fname);
    let target = resolve_non_colliding_path(&desired);
    std::fs::rename(file_path, &target)?;
    Ok(target)
}

/// Availability status of optional media power-tools on the host system.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SidecarStatus {
    pub ffmpeg_available: bool,
    pub ytdlp_available: bool,
}

/// Probes whether `ffmpeg` and `yt-dlp` are accessible on the system `PATH`.
#[must_use]
pub fn detect_sidecars() -> SidecarStatus {
    SidecarStatus {
        ffmpeg_available: is_tool_available("ffmpeg", &["-version"]),
        ytdlp_available: is_tool_available("yt-dlp", &["--version"]),
    }
}

fn is_tool_available(bin: &str, args: &[&str]) -> bool {
    Command::new(bin)
        .args(args)
        .output()
        .is_ok_and(|out| out.status.success())
}

/// Losslessly remuxes an HLS `.ts` file to `.mp4` using `ffmpeg -c copy` if installed.
///
/// Returns the `.mp4` path on success, or leaves `input_ts` untouched and returns `Ok(input_ts)`
/// when `ffmpeg` is unavailable.
pub async fn remux_ts_to_mp4_if_available(input_ts: PathBuf) -> Result<PathBuf> {
    tokio::task::spawn_blocking(move || {
        if !is_tool_available("ffmpeg", &["-version"]) {
            return Ok(input_ts);
        }
        let desired_mp4 = input_ts.with_extension("mp4");
        let output_mp4 = resolve_non_colliding_path(&desired_mp4);

        let status = Command::new("ffmpeg")
            .args(["-y", "-i"])
            .arg(&input_ts)
            .args(["-c", "copy", "-movflags", "+faststart"])
            .arg(&output_mp4)
            .output()?;

        if status.status.success() && output_mp4.exists() {
            let _ = std::fs::remove_file(&input_ts);
            Ok(output_mp4)
        } else {
            Ok(input_ts)
        }
    })
    .await
    .map_err(|e| VayulynError::Io(std::io::Error::other(e)))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_and_auto_sorts_files_by_category() {
        assert_eq!(
            FileCategory::from_filename("movie.mkv"),
            FileCategory::Videos
        );
        assert_eq!(
            FileCategory::from_filename("installer.msi"),
            FileCategory::Programs
        );
        assert_eq!(
            FileCategory::from_filename("backup.tar.zst"),
            FileCategory::Archives
        );
        assert_eq!(
            FileCategory::from_filename("report.PDF"),
            FileCategory::Documents
        );

        let dir = std::env::temp_dir().join(format!("vayulyn-sort-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let src = dir.join("release.zip");
        std::fs::write(&src, b"zip-content").expect("write");

        let moved = auto_sort_file(&src, &dir).expect("auto sort");
        assert_eq!(moved, dir.join("Archives").join("release.zip"));
        assert!(moved.exists());
        assert!(!src.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
