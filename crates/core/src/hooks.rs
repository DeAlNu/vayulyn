//! Post-download automation hooks, Zip-Slip safe archive extractor, system shutdown,
//! and optional `FFmpeg` / `yt-dlp` sidecar adapters.

use std::collections::HashSet;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use zip::ZipArchive;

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
            "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "zst" | "bin" | "r00" | "r01"
            | "001" => Self::Archives,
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
        .ok_or_else(|| VayulynError::Io(io::Error::other("invalid file path")))?;

    let category = FileCategory::from_filename(fname);
    let target_dir = base_dir.join(category.folder_name());
    std::fs::create_dir_all(&target_dir)?;

    let desired = target_dir.join(fname);
    let target = resolve_non_colliding_path(&desired);
    std::fs::rename(file_path, &target)?;
    Ok(target)
}

/// Safely extracts a `.zip` archive into a sibling directory, defending against Zip-Slip
/// (`../`) path traversal attacks.
pub async fn extract_zip_safe(zip_path: PathBuf) -> Result<PathBuf> {
    tokio::task::spawn_blocking(move || extract_zip_safe_sync(&zip_path))
        .await
        .map_err(|e| VayulynError::Io(io::Error::other(e)))?
}

/// Synchronous Zip-Slip safe extractor.
pub fn extract_zip_safe_sync(zip_path: &Path) -> Result<PathBuf> {
    let file = File::open(zip_path)?;
    let mut archive =
        ZipArchive::new(file).map_err(|e| VayulynError::Io(io::Error::other(e.to_string())))?;

    let stem = zip_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("extracted");
    let parent = zip_path.parent().unwrap_or_else(|| Path::new("."));
    let out_dir = resolve_non_colliding_path(&parent.join(stem));
    std::fs::create_dir_all(&out_dir)?;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| VayulynError::Io(io::Error::other(e.to_string())))?;
        // `enclosed_name()` rejects absolute paths and `..` traversal components.
        let Some(safe_rel) = entry.enclosed_name() else {
            continue;
        };
        let out_path = out_dir.join(safe_rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out_path)?;
        } else {
            if let Some(p) = out_path.parent() {
                std::fs::create_dir_all(p)?;
            }
            let mut out_file = File::create(&out_path)?;
            io::copy(&mut entry, &mut out_file)?;
        }
    }

    Ok(out_dir)
}

/// Availability & resolved binary paths of optional media sidecar tools (`FFmpeg`, `yt-dlp`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SidecarStatus {
    pub ffmpeg_available: bool,
    pub ytdlp_available: bool,
    pub ffmpeg_path: Option<String>,
    pub ytdlp_path: Option<String>,
}

/// Applies Windows `CREATE_NO_WINDOW` (`0x0800_0000`) so background helper tools
/// (`yt-dlp`, `ffmpeg`, `shutdown`) NEVER flash a black CMD console window over the GUI.
#[cfg(windows)]
pub fn hide_console_window(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
pub fn hide_console_window(_cmd: &mut Command) {}

/// Cooperative cancellation & OS process-tree terminator for streaming `yt-dlp` jobs.
#[derive(Debug, Clone, Default)]
pub struct MediaCancelHandle {
    cancelled: Arc<AtomicBool>,
    pid: Arc<AtomicU32>,
}

impl MediaCancelHandle {
    /// Creates a fresh cancellation handle.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns whether cancellation has been requested.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// Registers the spawned child PID (and kills it immediately if already cancelled).
    pub fn set_pid(&self, pid: u32) {
        self.pid.store(pid, Ordering::SeqCst);
        if self.is_cancelled() {
            kill_process_tree(pid);
        }
    }

    /// Marks the job cancelled and terminates the child process tree immediately.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        let pid = self.pid.swap(0, Ordering::SeqCst);
        if pid > 0 {
            kill_process_tree(pid);
        }
    }
}

/// Kills a spawned sidecar process and all of its children (e.g., `PyInstaller` onefile `yt-dlp`).
pub fn kill_process_tree(pid: u32) {
    if pid == 0 {
        return;
    }
    #[cfg(windows)]
    {
        let mut cmd = Command::new("taskkill");
        cmd.args(["/F", "/T", "/PID", &pid.to_string()]);
        hide_console_window(&mut cmd);
        let _ = cmd.output();
    }
    #[cfg(not(windows))]
    {
        let mut cmd = Command::new("kill");
        cmd.args(["-9", &pid.to_string()]);
        let _ = cmd.output();
    }
}

/// Resolves a binary either inside `local_bin_dir` (e.g. `%LOCALAPPDATA%\Vayulyn\bin`) or on `PATH`.
#[must_use]
pub fn resolve_tool_binary(bin_name: &str, local_bin_dir: Option<&Path>) -> Option<PathBuf> {
    if let Some(dir) = local_bin_dir {
        #[cfg(windows)]
        let candidate = dir.join(format!("{bin_name}.exe"));
        #[cfg(not(windows))]
        let candidate = dir.join(bin_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    let check_arg = if bin_name == "ffmpeg" {
        "-version"
    } else {
        "--version"
    };
    let mut cmd = Command::new(bin_name);
    cmd.arg(check_arg);
    hide_console_window(&mut cmd);
    if cmd.output().is_ok_and(|o| o.status.success()) {
        return Some(PathBuf::from(bin_name));
    }
    None
}

/// Probes whether `ffmpeg` and `yt-dlp` are accessible locally or on the system `PATH`.
#[must_use]
pub fn detect_sidecars(local_bin_dir: Option<&Path>) -> SidecarStatus {
    let ffmpeg = resolve_tool_binary("ffmpeg", local_bin_dir);
    let ytdlp = resolve_tool_binary("yt-dlp", local_bin_dir);
    SidecarStatus {
        ffmpeg_available: ffmpeg.is_some(),
        ytdlp_available: ytdlp.is_some(),
        ffmpeg_path: ffmpeg.map(|p| p.to_string_lossy().into_owned()),
        ytdlp_path: ytdlp.map(|p| p.to_string_lossy().into_owned()),
    }
}

/// A single selectable media quality option returned by `yt-dlp`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaFormatOption {
    pub format_id: String,
    pub ext: String,
    pub resolution: String,
    pub note: String,
    pub filesize: Option<u64>,
    pub has_video: bool,
    pub has_audio: bool,
}

/// Single selectable video item inside a playlist (`--flat-playlist`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistEntry {
    pub index: usize,
    pub id: String,
    pub title: String,
    pub url: String,
    pub duration_secs: Option<u64>,
}

/// Extracted metadata for a media page URL (1,000+ supported sites via `yt-dlp`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaExtractInfo {
    pub title: String,
    pub uploader: Option<String>,
    pub duration_secs: Option<u64>,
    pub thumbnail: Option<String>,
    pub webpage_url: String,
    pub formats: Vec<MediaFormatOption>,
    #[serde(default)]
    pub playlist_entries: Vec<PlaylistEntry>,
}

/// Runs `yt-dlp --dump-single-json` (hidden console!) to extract available video/audio formats
/// or selectable playlist items.
#[allow(clippy::too_many_lines)]
pub async fn probe_ytdlp_media(
    url: String,
    local_bin_dir: Option<PathBuf>,
) -> Result<MediaExtractInfo> {
    tokio::task::spawn_blocking(move || {
        let bin = resolve_tool_binary("yt-dlp", local_bin_dir.as_deref()).ok_or_else(|| {
            VayulynError::Io(io::Error::new(
                io::ErrorKind::NotFound,
                "yt-dlp is not installed — click 'Auto-Install yt-dlp' in Vayulyn to enable 1,000+ media sites",
            ))
        })?;

        // Treat explicit `/playlist` URLs or non-auto-mix `list=` URLs as playlists.
        // Auto-generated YouTube Radio/Mix lists (`list=RD...`) on `/watch?v=` should probe the single video!
        let is_explicit_playlist = url.contains("/playlist");
        let has_non_mix_list = url.contains("list=") && !url.contains("list=RD");
        let is_playlist_url = is_explicit_playlist || has_non_mix_list;
        let mut cmd = Command::new(&bin);
        if is_playlist_url {
            cmd.args(["--dump-single-json", "--flat-playlist", "--no-warnings", &url]);
        } else {
            cmd.args(["--dump-single-json", "--no-playlist", "--no-warnings", &url]);
        }
        hide_console_window(&mut cmd);
        let out = cmd.output()?;

        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(VayulynError::Io(io::Error::other(format!(
                "yt-dlp probe failed: {stderr}"
            ))));
        }

        let val: serde_json::Value = serde_json::from_slice(&out.stdout)?;
        let title = val
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("Untitled Media")
            .to_string();
        let uploader = val
            .get("uploader")
            .and_then(|v| v.as_str())
            .map(ToString::to_string);
        let duration_secs = val.get("duration").and_then(serde_json::Value::as_u64);
        let thumbnail = val
            .get("thumbnail")
            .and_then(|v| v.as_str())
            .map(ToString::to_string);
        let webpage_url = val
            .get("webpage_url")
            .and_then(|v| v.as_str())
            .unwrap_or(&url)
            .to_string();

        let mut formats = Vec::new();
        if let Some(arr) = val.get("formats").and_then(|v| v.as_array()) {
            for f in arr {
                let format_id = f
                    .get("format_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let ext = f
                    .get("ext")
                    .and_then(|v| v.as_str())
                    .unwrap_or("mp4")
                    .to_string();
                if format_id.is_empty() || ext == "mhtml" {
                    continue;
                }
                let vcodec = f.get("vcodec").and_then(|v| v.as_str()).unwrap_or("none");
                let acodec = f.get("acodec").and_then(|v| v.as_str()).unwrap_or("none");
                let has_video = vcodec != "none";
                let has_audio = acodec != "none";
                if !has_video && !has_audio {
                    continue;
                }
                let resolution = f
                    .get("resolution")
                    .and_then(|v| v.as_str())
                    .unwrap_or(if has_video { "video" } else { "audio only" })
                    .to_string();
                let note = f
                    .get("format_note")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let filesize = f
                    .get("filesize")
                    .or_else(|| f.get("filesize_approx"))
                    .and_then(serde_json::Value::as_u64);

                formats.push(MediaFormatOption {
                    format_id,
                    ext,
                    resolution,
                    note,
                    filesize,
                    has_video,
                    has_audio,
                });
            }
        }
        formats.reverse();

        let mut playlist_entries = Vec::new();
        let mut seen_entry_urls = HashSet::new();
        if let Some(entries) = val.get("entries").and_then(|v| v.as_array()) {
            for (idx, item) in entries.iter().enumerate() {
                let id = item
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let entry_title = item
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Untitled")
                    .to_string();
                let entry_url = item.get("url").and_then(|v| v.as_str()).map_or_else(
                    || {
                        if id.is_empty() {
                            webpage_url.clone()
                        } else {
                            format!("https://www.youtube.com/watch?v={id}")
                        }
                    },
                    |u| {
                        if u.starts_with("http://") || u.starts_with("https://") {
                            u.to_string()
                        } else {
                            format!("https://www.youtube.com/watch?v={u}")
                        }
                    },
                );
                if !seen_entry_urls.insert(entry_url.clone()) {
                    continue;
                }
                let dur = item.get("duration").and_then(serde_json::Value::as_u64);
                playlist_entries.push(PlaylistEntry {
                    index: idx + 1,
                    id,
                    title: entry_title,
                    url: entry_url,
                    duration_secs: dur,
                });
            }
        }

        Ok(MediaExtractInfo {
            title,
            uploader,
            duration_secs,
            thumbnail,
            webpage_url,
            formats,
            playlist_entries,
        })
    })
    .await
    .map_err(|e| VayulynError::Io(io::Error::other(e)))?
}

/// Live progress snapshot parsed from `yt-dlp --newline` stdout lines.
#[derive(Debug, Clone, PartialEq)]
pub struct YtdlpProgress {
    pub percent: f64,
    pub total_bytes: Option<u64>,
    pub speed_bps: u64,
    pub eta_secs: Option<u64>,
    pub destination: Option<PathBuf>,
}

/// Parses a `yt-dlp --newline` progress line such as:
/// `[download]  42.3% of   48.12MiB at    5.14MiB/s ETA 00:05`
#[must_use]
pub fn parse_ytdlp_progress_line(line: &str) -> Option<YtdlpProgress> {
    let trimmed = line.trim();
    if let Some(dest) = trimmed.strip_prefix("[download] Destination:") {
        return Some(YtdlpProgress {
            percent: 0.0,
            total_bytes: None,
            speed_bps: 0,
            eta_secs: None,
            destination: Some(PathBuf::from(dest.trim())),
        });
    }
    if let Some(merged) = trimmed.strip_prefix("[Merger] Merging formats into \"") {
        let cleaned = merged.trim_end_matches('"');
        return Some(YtdlpProgress {
            percent: 99.0,
            total_bytes: None,
            speed_bps: 0,
            eta_secs: Some(0),
            destination: Some(PathBuf::from(cleaned)),
        });
    }

    let rest = trimmed.strip_prefix("[download]")?.trim();
    let pct_end = rest.find('%')?;
    let percent = rest[..pct_end].trim().parse::<f64>().ok()?;

    let total_bytes = rest.find(" of ").and_then(|idx| {
        let after = rest[idx + 4..].trim_start().trim_start_matches('~');
        let token = after.split_whitespace().next()?;
        parse_human_bytes(token)
    });

    let speed_bps = rest
        .find(" at ")
        .and_then(|idx| {
            let after = rest[idx + 4..].trim_start();
            let token = after.split_whitespace().next()?.trim_end_matches("/s");
            parse_human_bytes(token)
        })
        .unwrap_or(0);

    let eta_secs = rest.find("ETA ").and_then(|idx| {
        let token = rest[idx + 4..].split_whitespace().next()?;
        parse_mm_ss(token)
    });

    Some(YtdlpProgress {
        percent,
        total_bytes,
        speed_bps,
        eta_secs,
        destination: None,
    })
}

fn parse_human_bytes(raw: &str) -> Option<u64> {
    let s = raw.trim();
    let units: &[(&str, f64)] = &[
        ("GiB", 1024.0 * 1024.0 * 1024.0),
        ("MiB", 1024.0 * 1024.0),
        ("KiB", 1024.0),
        ("GB", 1_000_000_000.0),
        ("MB", 1_000_000.0),
        ("KB", 1_000.0),
        ("B", 1.0),
    ];
    for &(suffix, mult) in units {
        if let Some(num_str) = s.strip_suffix(suffix) {
            let val = num_str.trim().parse::<f64>().ok()?;
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            return Some((val * mult).max(0.0) as u64);
        }
    }
    None
}

fn parse_mm_ss(raw: &str) -> Option<u64> {
    let parts: Vec<&str> = raw.trim().split(':').collect();
    match parts.len() {
        2 => Some(parts[0].parse::<u64>().ok()? * 60 + parts[1].parse::<u64>().ok()?),
        3 => Some(
            parts[0].parse::<u64>().ok()? * 3600
                + parts[1].parse::<u64>().ok()? * 60
                + parts[2].parse::<u64>().ok()?,
        ),
        _ => None,
    }
}

fn resolve_effective_ytdlp_format(
    format_spec: Option<&str>,
    audio_only: bool,
    has_ffmpeg: bool,
) -> (String, bool) {
    if audio_only {
        if has_ffmpeg {
            return ("bestaudio/best".to_string(), false);
        }
        return ("bestaudio[ext=m4a]/bestaudio/best".to_string(), false);
    }

    let requested = format_spec.map(str::trim).filter(|s| !s.is_empty());
    if has_ffmpeg {
        match requested {
            Some(spec) if spec != "bestvideo+bestaudio/best" => {
                // Append a safe fallback chain so a single missing/expired format ID never hard-fails.
                let chain = if spec.contains('/') {
                    format!("{spec}/bestvideo+bestaudio/best")
                } else {
                    format!("{spec}+bestaudio/{spec}/bestvideo+bestaudio/best")
                };
                (chain, true)
            }
            _ => ("bestvideo+bestaudio/best".to_string(), true),
        }
    } else {
        // Without FFmpeg: prefer a pre-muxed single-file MP4 when available,
        // but ALWAYS fall back to adaptive streams (`bv*+ba/b`) so modern YouTube videos
        // that omit combined streams never fail with "Requested format is not available"!
        match requested {
            Some(spec) if spec != "bestvideo+bestaudio/best" => (
                format!("{spec}/best[ext=mp4]/best/bv*[ext=mp4]+ba[ext=m4a]/bv*+ba/b"),
                false,
            ),
            _ => (
                "best[ext=mp4]/best/bv*[ext=mp4]+ba[ext=m4a]/bv*+ba/b".to_string(),
                false,
            ),
        }
    }
}

/// Streams a `yt-dlp` download line-by-line (zero console window!), supporting optional
/// partial time-range clipping (`clip_range`, e.g., `"00:30-02:15"`), process-tree cancellation,
/// and automatic format-fallback retry when a requested format is unavailable.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub async fn download_ytdlp_media_streaming<F>(
    url: String,
    format_spec: Option<String>,
    audio_only: bool,
    clip_range: Option<String>,
    save_dir: PathBuf,
    local_bin_dir: Option<PathBuf>,
    cancel_handle: Option<MediaCancelHandle>,
    mut on_progress: F,
) -> Result<PathBuf>
where
    F: FnMut(YtdlpProgress) + Send + 'static,
{
    tokio::task::spawn_blocking(move || {
        use std::io::{BufRead, BufReader};
        use std::process::Stdio;

        if cancel_handle
            .as_ref()
            .is_some_and(MediaCancelHandle::is_cancelled)
        {
            return Err(VayulynError::Io(io::Error::new(
                io::ErrorKind::Interrupted,
                "media download cancelled",
            )));
        }

        let bin = resolve_tool_binary("yt-dlp", local_bin_dir.as_deref()).ok_or_else(|| {
            VayulynError::Io(io::Error::new(
                io::ErrorKind::NotFound,
                "yt-dlp is not installed",
            ))
        })?;
        std::fs::create_dir_all(&save_dir)?;

        let ffmpeg_bin = resolve_tool_binary("ffmpeg", local_bin_dir.as_deref());
        let has_ffmpeg = ffmpeg_bin.is_some();

        let has_clip = clip_range
            .as_deref()
            .map(str::trim)
            .is_some_and(|s| !s.is_empty());
        let output_template = if has_clip {
            "%(title)s [clip].%(ext)s"
        } else {
            "%(title)s.%(ext)s"
        };

        let (effective_fmt, merge_mp4) =
            resolve_effective_ytdlp_format(format_spec.as_deref(), audio_only, has_ffmpeg);

        // Attempt 0: use resolved format chain.
        // Attempt 1 (auto-fallback): if yt-dlp reports "Requested format is not available",
        // retry once without `-f` so yt-dlp's own native extractor picks the best valid stream.
        for attempt in 0..2 {
            let mut cmd = Command::new(&bin);
            hide_console_window(&mut cmd);
            cmd.args([
                "--newline",
                "--progress",
                "--no-playlist",
                "--no-warnings",
                "-P",
            ])
            .arg(&save_dir)
            .args([
                "-o",
                output_template,
                "--print",
                "after_move:VAYULYN_FINAL:%(filepath)s",
            ]);

            if let Some(ref ffmpeg) = ffmpeg_bin {
                if let Some(parent) = ffmpeg.parent() {
                    if !parent.as_os_str().is_empty() {
                        cmd.arg("--ffmpeg-location").arg(parent);
                    }
                }
            }

            if let Some(section) = clip_range
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let spec = if section.starts_with('*') {
                    section.to_string()
                } else {
                    format!("*{section}")
                };
                cmd.args(["--download-sections", &spec]);
            }

            if attempt == 0 {
                if audio_only {
                    cmd.args(["-f", &effective_fmt]);
                    if has_ffmpeg {
                        cmd.args(["-x", "--audio-format", "mp3"]);
                    }
                } else {
                    cmd.args(["-f", &effective_fmt]);
                    if merge_mp4 {
                        cmd.args(["--merge-output-format", "mp4"]);
                    }
                }
            } else if audio_only && has_ffmpeg {
                cmd.args(["-x", "--audio-format", "mp3"]);
            } else if has_ffmpeg {
                cmd.args(["--merge-output-format", "mp4"]);
            }

            cmd.arg(&url).stdout(Stdio::piped()).stderr(Stdio::piped());

            let mut child = cmd.spawn()?;
            if let Some(ref handle) = cancel_handle {
                handle.set_pid(child.id());
            }
            let stdout = child.stdout.take().ok_or_else(|| {
                VayulynError::Io(io::Error::other("failed to capture yt-dlp stdout"))
            })?;

            let mut final_path: Option<PathBuf> = None;
            let reader = BufReader::new(stdout);
            for line in reader.lines().map_while(std::result::Result::ok) {
                if cancel_handle
                    .as_ref()
                    .is_some_and(MediaCancelHandle::is_cancelled)
                {
                    break;
                }
                if let Some(fp) = line.trim().strip_prefix("VAYULYN_FINAL:") {
                    final_path = Some(PathBuf::from(fp.trim()));
                } else if let Some(prog) = parse_ytdlp_progress_line(&line) {
                    if let Some(ref dest) = prog.destination {
                        final_path = Some(dest.clone());
                    }
                    on_progress(prog);
                }
            }

            let output = child.wait_with_output()?;
            if cancel_handle
                .as_ref()
                .is_some_and(MediaCancelHandle::is_cancelled)
            {
                return Err(VayulynError::Io(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "media download cancelled",
                )));
            }

            if output.status.success() {
                return Ok(final_path.unwrap_or(save_dir));
            }

            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            if attempt == 0 && stderr.contains("Requested format is not available") {
                continue;
            }
            return Err(VayulynError::Io(io::Error::other(format!(
                "yt-dlp download failed: {stderr}"
            ))));
        }

        Err(VayulynError::Io(io::Error::other(
            "yt-dlp download failed after format fallback",
        )))
    })
    .await
    .map_err(|e| VayulynError::Io(io::Error::other(e)))?
}

/// Extracts `ffmpeg` and `ffprobe` executables from an official `FFmpeg-Builds` ZIP archive
/// straight into `bin_dir` (e.g., `%LOCALAPPDATA%\Vayulyn\bin`), then deletes the temporary ZIP.
pub async fn extract_ffmpeg_binaries_from_zip(
    zip_path: PathBuf,
    bin_dir: PathBuf,
) -> Result<PathBuf> {
    tokio::task::spawn_blocking(move || {
        std::fs::create_dir_all(&bin_dir)?;
        let file = File::open(&zip_path)?;
        let mut archive = ZipArchive::new(file)
            .map_err(|e| VayulynError::Io(io::Error::other(format!("invalid ffmpeg zip: {e}"))))?;

        #[cfg(windows)]
        let targets: &[&str] = &["ffmpeg.exe", "ffprobe.exe"];
        #[cfg(not(windows))]
        let targets: &[&str] = &["ffmpeg", "ffprobe"];

        let mut ffmpeg_installed: Option<PathBuf> = None;

        for i in 0..archive.len() {
            let mut entry = archive
                .by_index(i)
                .map_err(|e| VayulynError::Io(io::Error::other(format!("zip entry error: {e}"))))?;
            if entry.is_dir() {
                continue;
            }
            let Some(enclosed) = entry.enclosed_name() else {
                continue;
            };
            let Some(fname) = enclosed.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if targets.iter().any(|t| t.eq_ignore_ascii_case(fname)) {
                let dest = bin_dir.join(fname);
                let mut out = File::create(&dest)?;
                io::copy(&mut entry, &mut out)?;
                if fname.to_ascii_lowercase().starts_with("ffmpeg") {
                    ffmpeg_installed = Some(dest);
                }
            }
        }

        let _ = std::fs::remove_file(&zip_path);
        ffmpeg_installed.ok_or_else(|| {
            VayulynError::Io(io::Error::new(
                io::ErrorKind::NotFound,
                "ffmpeg binary not found inside downloaded archive",
            ))
        })
    })
    .await
    .map_err(|e| VayulynError::Io(io::Error::other(e)))?
}

/// Downloads a video or audio track via `yt-dlp` (using `FFmpeg` automatically if available).
pub async fn download_ytdlp_media(
    url: String,
    format_spec: Option<String>,
    audio_only: bool,
    save_dir: PathBuf,
    local_bin_dir: Option<PathBuf>,
) -> Result<String> {
    tokio::task::spawn_blocking(move || {
        let bin = resolve_tool_binary("yt-dlp", local_bin_dir.as_deref()).ok_or_else(|| {
            VayulynError::Io(io::Error::new(
                io::ErrorKind::NotFound,
                "yt-dlp is not installed",
            ))
        })?;
        std::fs::create_dir_all(&save_dir)?;

        let mut cmd = Command::new(bin);
        hide_console_window(&mut cmd);
        cmd.args(["--no-playlist", "--no-warnings", "-P"])
            .arg(&save_dir)
            .args(["-o", "%(title)s.%(ext)s"]);

        if let Some(ffmpeg) = resolve_tool_binary("ffmpeg", local_bin_dir.as_deref()) {
            if let Some(parent) = ffmpeg.parent() {
                if !parent.as_os_str().is_empty() {
                    cmd.arg("--ffmpeg-location").arg(parent);
                }
            }
        }

        if audio_only {
            cmd.args(["-f", "bestaudio/best", "-x", "--audio-format", "mp3"]);
        } else if let Some(spec) = format_spec.filter(|s| !s.trim().is_empty()) {
            cmd.args(["-f", &spec]);
        } else {
            cmd.args(["-f", "bestvideo+bestaudio/best"]);
        }

        cmd.arg(&url);
        let out = cmd.output()?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(VayulynError::Io(io::Error::other(format!(
                "yt-dlp download failed: {stderr}"
            ))));
        }

        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    })
    .await
    .map_err(|e| VayulynError::Io(io::Error::other(e)))?
}

/// Losslessly remuxes an HLS `.ts` file to `.mp4` using `ffmpeg -c copy` if installed.
pub async fn remux_ts_to_mp4_if_available(
    input_ts: PathBuf,
    local_bin_dir: Option<PathBuf>,
) -> Result<PathBuf> {
    tokio::task::spawn_blocking(move || {
        let Some(ffmpeg) = resolve_tool_binary("ffmpeg", local_bin_dir.as_deref()) else {
            return Ok(input_ts);
        };
        let desired_mp4 = input_ts.with_extension("mp4");
        let output_mp4 = resolve_non_colliding_path(&desired_mp4);

        let mut cmd = Command::new(ffmpeg);
        hide_console_window(&mut cmd);
        let status = cmd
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
    .map_err(|e| VayulynError::Io(io::Error::other(e)))?
}

/// Muxes separate DASH video & audio tracks into one `.mp4` via `ffmpeg -c copy`.
pub async fn mux_video_and_audio_if_available(
    video_part: PathBuf,
    audio_part: PathBuf,
    final_dest: PathBuf,
) -> Result<PathBuf> {
    tokio::task::spawn_blocking(move || {
        let Some(ffmpeg) = resolve_tool_binary("ffmpeg", None) else {
            let saved = resolve_non_colliding_path(&final_dest);
            std::fs::rename(&video_part, &saved)?;
            let _ = std::fs::remove_file(&audio_part);
            return Ok(saved);
        };
        let target = resolve_non_colliding_path(&final_dest);
        let mut cmd = Command::new(ffmpeg);
        hide_console_window(&mut cmd);
        let status = cmd
            .args(["-y", "-i"])
            .arg(&video_part)
            .args(["-i"])
            .arg(&audio_part)
            .args(["-c", "copy", "-movflags", "+faststart"])
            .arg(&target)
            .output()?;

        if status.status.success() && target.exists() {
            let _ = std::fs::remove_file(&video_part);
            let _ = std::fs::remove_file(&audio_part);
            Ok(target)
        } else {
            let saved = resolve_non_colliding_path(&final_dest);
            std::fs::rename(&video_part, &saved)?;
            let _ = std::fs::remove_file(&audio_part);
            Ok(saved)
        }
    })
    .await
    .map_err(|e| VayulynError::Io(io::Error::other(e)))?
}

/// Schedules an OS shutdown with a 60-second grace period (Windows & Linux).
pub fn schedule_system_shutdown() -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("shutdown");
        hide_console_window(&mut cmd);
        cmd.args([
            "/s",
            "/t",
            "60",
            "/c",
            "Vayulyn: all queued downloads completed.",
        ])
        .spawn()?;
    }
    #[cfg(target_os = "linux")]
    {
        Command::new("shutdown").args(["-h", "+1"]).spawn()?;
    }
    Ok(())
}

/// Cancels a previously scheduled OS shutdown.
pub fn cancel_system_shutdown() -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("shutdown");
        hide_console_window(&mut cmd);
        let _ = cmd.arg("/a").spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = Command::new("shutdown").arg("-c").spawn();
    }
    Ok(())
}

/// Keeps the OS awake while active downloads run (100% safe Rust, zero `unsafe` blocks).
///
/// On Windows, spawns a single hidden helper process calling `SetThreadExecutionState`
/// (`ES_CONTINUOUS | ES_SYSTEM_REQUIRED`) until dropped. Dropping this guard closes the
/// pipe and terminates the helper, immediately releasing the wake-lock.
pub struct WakeLockGuard {
    #[cfg(windows)]
    stdin: Option<std::process::ChildStdin>,
    #[cfg(windows)]
    child: std::process::Child,
}

impl WakeLockGuard {
    /// Attempts to acquire a system wake-lock. Returns `None` if unavailable on this platform.
    #[must_use]
    pub fn acquire() -> Option<Self> {
        #[cfg(windows)]
        {
            use std::process::Stdio;
            let script = r#"
$code = '[DllImport("kernel32.dll")] public static extern uint SetThreadExecutionState(uint esFlags);'
$t = Add-Type -MemberDefinition $code -Name 'VayulynWake' -Namespace 'Win32' -PassThru
$t::SetThreadExecutionState(0x80000001) | Out-Null
[Console]::In.ReadLine() | Out-Null
$t::SetThreadExecutionState(0x80000000) | Out-Null
"#;
            let mut cmd = Command::new("powershell");
            cmd.args(["-NoProfile", "-NonInteractive", "-Command", script])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            hide_console_window(&mut cmd);
            let mut child = cmd.spawn().ok()?;
            let stdin = child.stdin.take();
            Some(Self { stdin, child })
        }
        #[cfg(not(windows))]
        {
            None
        }
    }
}

impl Drop for WakeLockGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            drop(self.stdin.take());
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// Fast internet connectivity probe used by the auto-reconnect download watcher.
///
/// Tries direct TCP connects to well-known public endpoints first (zero HTTP overhead),
/// then falls back to an HTTP HEAD check through the configured `client` (so users behind
/// HTTP/SOCKS5 proxies are detected accurately).
pub async fn check_internet_connectivity(client: &reqwest::Client) -> bool {
    use std::time::Duration;
    for addr in ["1.1.1.1:443", "8.8.8.8:443"] {
        if let Ok(Ok(_)) =
            tokio::time::timeout(Duration::from_secs(3), tokio::net::TcpStream::connect(addr)).await
        {
            return true;
        }
    }
    tokio::time::timeout(
        Duration::from_secs(4),
        client.head("https://www.google.com/generate_204").send(),
    )
    .await
    .is_ok_and(|res| res.is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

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

    #[test]
    fn extracts_zip_safely_and_blocks_zip_slip() {
        let dir = std::env::temp_dir().join(format!("vayulyn-zip-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let zip_path = dir.join("bundle.zip");

        {
            let file = File::create(&zip_path).expect("create zip");
            let mut zw = zip::ZipWriter::new(file);
            let opts = SimpleFileOptions::default();
            zw.start_file("hello.txt", opts).expect("start safe");
            zw.write_all(b"safe-data").expect("write safe");
            zw.start_file("../../escape.txt", opts)
                .expect("start traversal");
            zw.write_all(b"evil").expect("write traversal");
            zw.finish().expect("finish zip");
        }

        let extracted_dir = extract_zip_safe_sync(&zip_path).expect("extract zip");
        assert_eq!(
            std::fs::read(extracted_dir.join("hello.txt")).expect("read safe"),
            b"safe-data"
        );
        assert!(!dir.join("escape.txt").exists());
        assert!(!dir.parent().unwrap_or(&dir).join("escape.txt").exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_ytdlp_streaming_progress_lines() {
        let line = "[download]  42.5% of   50.00MiB at    5.00MiB/s ETA 00:06";
        let p = parse_ytdlp_progress_line(line).expect("should parse progress");
        assert!((p.percent - 42.5).abs() < 0.01);
        assert_eq!(p.total_bytes, Some(50 * 1024 * 1024));
        assert_eq!(p.speed_bps, 5 * 1024 * 1024);
        assert_eq!(p.eta_secs, Some(6));
    }
}
