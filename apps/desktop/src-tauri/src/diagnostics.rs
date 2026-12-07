//! Persistent rotating diagnostics logger and in-memory ring buffer for Vayulyn Desktop.
//!
//! Writes structured log lines to `%LOCALAPPDATA%\Vayulyn\logs\vayulyn.log` (automatically
//! rotating at 5 MiB) and broadcasts live `vayulyn://log` events to the Desktop UI so both
//! end users and developers can inspect errors, sidecar commands, and network events instantly.

use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

const MAX_IN_MEMORY_LOGS: usize = 1000;
const MAX_LOG_FILE_BYTES: u64 = 5 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

impl std::fmt::Display for LogLevel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Debug => write!(f, "DEBUG"),
            Self::Info => write!(f, "INFO"),
            Self::Warn => write!(f, "WARN"),
            Self::Error => write!(f, "ERROR"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEntry {
    pub id: u64,
    pub timestamp: String,
    pub level: LogLevel,
    pub component: String,
    pub message: String,
    pub details: Option<String>,
}

#[derive(Clone)]
pub struct DiagnosticsLogger {
    log_dir: PathBuf,
    log_file: PathBuf,
    entries: Arc<Mutex<VecDeque<LogEntry>>>,
    seq: Arc<AtomicU64>,
    app_handle: Arc<Mutex<Option<AppHandle>>>,
}

impl DiagnosticsLogger {
    /// Initializes the persistent logger under `data_dir/logs/vayulyn.log`.
    #[must_use]
    pub fn new(data_dir: &Path) -> Self {
        let log_dir = data_dir.join("logs");
        let _ = fs::create_dir_all(&log_dir);
        let log_file = log_dir.join("vayulyn.log");
        Self {
            log_dir,
            log_file,
            entries: Arc::new(Mutex::new(VecDeque::with_capacity(256))),
            seq: Arc::new(AtomicU64::new(0)),
            app_handle: Arc::new(Mutex::new(None)),
        }
    }

    /// Attaches the Tauri `AppHandle` so subsequent log entries stream live to the UI.
    pub fn attach_app(&self, app: AppHandle) {
        if let Ok(mut guard) = self.app_handle.lock() {
            *guard = Some(app);
        }
    }

    #[must_use]
    pub fn log_dir(&self) -> &Path {
        &self.log_dir
    }

    #[must_use]
    pub fn log_file(&self) -> &Path {
        &self.log_file
    }

    /// Records a structured log entry in memory, appends it to `vayulyn.log`, and emits to UI.
    pub fn record(
        &self,
        level: LogLevel,
        component: &str,
        message: impl Into<String>,
        details: Option<String>,
    ) {
        let id = self.seq.fetch_add(1, Ordering::Relaxed) + 1;
        let timestamp = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let entry = LogEntry {
            id,
            timestamp,
            level,
            component: component.to_string(),
            message: message.into(),
            details: details.filter(|d| !d.trim().is_empty()),
        };

        self.append_to_file(&entry);

        if let Ok(mut guard) = self.entries.lock() {
            if guard.len() >= MAX_IN_MEMORY_LOGS {
                guard.pop_front();
            }
            guard.push_back(entry.clone());
        }

        if let Ok(guard) = self.app_handle.lock() {
            if let Some(ref app) = *guard {
                let _ = app.emit("vayulyn://log", &entry);
            }
        }
    }

    pub fn info(&self, component: &str, message: impl Into<String>) {
        self.record(LogLevel::Info, component, message, None);
    }

    pub fn warn(&self, component: &str, message: impl Into<String>, details: Option<String>) {
        self.record(LogLevel::Warn, component, message, details);
    }

    pub fn error(&self, component: &str, message: impl Into<String>, details: Option<String>) {
        self.record(LogLevel::Error, component, message, details);
    }

    pub fn debug(&self, component: &str, message: impl Into<String>, details: Option<String>) {
        self.record(LogLevel::Debug, component, message, details);
    }

    /// Returns the most recent in-memory log entries (up to `limit`).
    #[must_use]
    pub fn recent(&self, limit: usize) -> Vec<LogEntry> {
        let Ok(guard) = self.entries.lock() else {
            return Vec::new();
        };
        let n = limit.min(guard.len());
        guard.iter().skip(guard.len() - n).cloned().collect()
    }

    /// Clears the in-memory ring buffer (does not erase the rotated archive on disk).
    pub fn clear_memory(&self) {
        if let Ok(mut guard) = self.entries.lock() {
            guard.clear();
        }
        self.info("system", "Cleared in-memory log console view");
    }

    /// Builds a Markdown diagnostic snapshot ready to paste for troubleshooting or bug reports.
    #[must_use]
    pub fn build_report(
        &self,
        version: &str,
        download_dir: &str,
        ytdlp_status: &str,
        ffmpeg_status: &str,
        settings_summary: &str,
    ) -> String {
        let mut out = String::new();
        out.push_str("# Vayulyn Diagnostic Report\n\n");
        out.push_str(&format!("- **Version:** `v{version}`\n"));
        out.push_str(&format!(
            "- **OS / Arch:** `{} / {}`\n",
            std::env::consts::OS,
            std::env::consts::ARCH
        ));
        out.push_str(&format!(
            "- **Generated:** `{}`\n",
            Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
        ));
        out.push_str(&format!("- **Download Dir:** `{download_dir}`\n"));
        out.push_str(&format!(
            "- **Log File:** `{}`\n",
            self.log_file.to_string_lossy()
        ));
        out.push_str(&format!("- **yt-dlp:** {ytdlp_status}\n"));
        out.push_str(&format!("- **FFmpeg:** {ffmpeg_status}\n"));
        out.push_str(&format!("- **Settings:** {settings_summary}\n\n"));
        out.push_str("## Recent Logs (latest 80)\n```log\n");

        for entry in self.recent(80) {
            out.push_str(&format!(
                "[{}] [{}] [{}] {}\n",
                entry.timestamp, entry.level, entry.component, entry.message
            ));
            if let Some(ref details) = entry.details {
                for line in details.lines().take(12) {
                    out.push_str(&format!("    | {line}\n"));
                }
            }
        }
        out.push_str("```\n");
        out
    }

    fn append_to_file(&self, entry: &LogEntry) {
        if let Ok(meta) = fs::metadata(&self.log_file) {
            if meta.len() >= MAX_LOG_FILE_BYTES {
                let backup = self.log_dir.join("vayulyn.log.1");
                let _ = fs::remove_file(&backup);
                let _ = fs::rename(&self.log_file, &backup);
            }
        }
        if let Ok(mut file) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.log_file)
        {
            let _ = writeln!(
                file,
                "[{}] [{}] [{}] {}",
                entry.timestamp, entry.level, entry.component, entry.message
            );
            if let Some(ref details) = entry.details {
                for line in details.lines() {
                    let _ = writeln!(file, "    | {line}");
                }
            }
        }
    }
}
