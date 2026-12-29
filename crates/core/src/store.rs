//! Crash-safe SQLite WAL state persistence for downloads and byte-range segments.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::config::ExpectedChecksum;
use crate::error::{Result, VayulynError};
use crate::segment::{Segment, SegmentStatus};

/// Persistent lifecycle state of a download task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadStatus {
    Queued,
    Probing,
    Downloading,
    Verifying,
    Paused,
    Completed,
    Failed,
    LinkExpired,
}

impl DownloadStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Probing => "probing",
            Self::Downloading => "downloading",
            Self::Verifying => "verifying",
            Self::Paused => "paused",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::LinkExpired => "link_expired",
        }
    }

    #[must_use]
    pub fn from_db_str(s: &str) -> Self {
        match s {
            "probing" => Self::Probing,
            "downloading" => Self::Downloading,
            "verifying" => Self::Verifying,
            "paused" => Self::Paused,
            "completed" => Self::Completed,
            "failed" => Self::Failed,
            "link_expired" => Self::LinkExpired,
            _ => Self::Queued,
        }
    }
}

/// Complete persisted snapshot of a download task.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadRecord {
    pub id: String,
    pub url: String,
    pub final_url: String,
    pub referrer_page_url: Option<String>,
    pub save_dir: PathBuf,
    pub filename: String,
    pub part_path: PathBuf,
    pub final_path: PathBuf,
    pub total_size: Option<u64>,
    pub downloaded_bytes: u64,
    pub supports_range: bool,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub content_type: Option<String>,
    pub status: DownloadStatus,
    pub error_message: Option<String>,
    pub headers: BTreeMap<String, String>,
    pub max_connections: usize,
    pub speed_limit_bps: Option<u64>,
    pub expected_checksum: Option<ExpectedChecksum>,
    pub verified_checksum: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Thread-safe SQLite WAL repository storing download metadata & segment checkpoints.
#[derive(Debug, Clone)]
pub struct StateStore {
    conn: Arc<Mutex<Connection>>,
}

impl StateStore {
    /// Opens or creates the SQLite WAL database at `db_path` and runs migrations.
    pub fn open(db_path: impl AsRef<Path>) -> Result<Self> {
        let path = db_path.as_ref();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }

        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;

             CREATE TABLE IF NOT EXISTS downloads (
                 id TEXT PRIMARY KEY,
                 url TEXT NOT NULL,
                 final_url TEXT NOT NULL,
                 referrer_page_url TEXT,
                 save_dir TEXT NOT NULL,
                 filename TEXT NOT NULL,
                 part_path TEXT NOT NULL,
                 final_path TEXT NOT NULL,
                 total_size INTEGER,
                 downloaded_bytes INTEGER NOT NULL DEFAULT 0,
                 supports_range INTEGER NOT NULL DEFAULT 0,
                 etag TEXT,
                 last_modified TEXT,
                 content_type TEXT,
                 status TEXT NOT NULL,
                 error_message TEXT,
                 headers_json TEXT NOT NULL DEFAULT '{}',
                 max_connections INTEGER NOT NULL DEFAULT 8,
                 speed_limit_bps INTEGER,
                 expected_checksum_json TEXT,
                 verified_checksum TEXT,
                 created_at TEXT NOT NULL,
                 updated_at TEXT NOT NULL
             );

             CREATE TABLE IF NOT EXISTS segments (
                 download_id TEXT NOT NULL,
                 segment_id INTEGER NOT NULL,
                 start_offset INTEGER NOT NULL,
                 end_offset INTEGER NOT NULL,
                 downloaded INTEGER NOT NULL,
                 status TEXT NOT NULL,
                 PRIMARY KEY (download_id, segment_id),
                 FOREIGN KEY (download_id) REFERENCES downloads(id) ON DELETE CASCADE
             );",
        )?;

        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    /// Recovers any downloads that were mid-flight when the process crashed or exited,
    /// marking them as `Paused` so the user or queue can safely resume them.
    pub fn recover_interrupted(&self) -> Result<usize> {
        let conn = self.lock_conn()?;
        let now = Utc::now().to_rfc3339();
        let affected = conn.execute(
            "UPDATE downloads SET status = 'paused', updated_at = ?1
             WHERE status IN ('downloading', 'probing', 'verifying')",
            params![now],
        )?;
        Ok(affected)
    }

    /// Inserts or updates a `DownloadRecord`.
    pub fn upsert_download(&self, rec: &DownloadRecord) -> Result<()> {
        let conn = self.lock_conn()?;
        let headers_json = serde_json::to_string(&rec.headers)?;
        let expected_json = rec
            .expected_checksum
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;

        #[allow(clippy::cast_possible_wrap)]
        let total_size_i64 = rec.total_size.map(|v| v as i64);
        #[allow(clippy::cast_possible_wrap)]
        let downloaded_i64 = rec.downloaded_bytes as i64;
        #[allow(clippy::cast_possible_wrap)]
        let max_conns_i64 = rec.max_connections as i64;
        #[allow(clippy::cast_possible_wrap)]
        let speed_limit_i64 = rec.speed_limit_bps.map(|v| v as i64);

        conn.execute(
            "INSERT INTO downloads (
                id, url, final_url, referrer_page_url, save_dir, filename,
                part_path, final_path, total_size, downloaded_bytes, supports_range,
                etag, last_modified, content_type, status, error_message,
                headers_json, max_connections, speed_limit_bps,
                expected_checksum_json, verified_checksum, created_at, updated_at
             ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6,
                ?7, ?8, ?9, ?10, ?11,
                ?12, ?13, ?14, ?15, ?16,
                ?17, ?18, ?19,
                ?20, ?21, ?22, ?23
             )
             ON CONFLICT(id) DO UPDATE SET
                url = excluded.url,
                final_url = excluded.final_url,
                referrer_page_url = excluded.referrer_page_url,
                save_dir = excluded.save_dir,
                filename = excluded.filename,
                part_path = excluded.part_path,
                final_path = excluded.final_path,
                total_size = excluded.total_size,
                downloaded_bytes = excluded.downloaded_bytes,
                supports_range = excluded.supports_range,
                etag = excluded.etag,
                last_modified = excluded.last_modified,
                content_type = excluded.content_type,
                status = excluded.status,
                error_message = excluded.error_message,
                headers_json = excluded.headers_json,
                max_connections = excluded.max_connections,
                speed_limit_bps = excluded.speed_limit_bps,
                expected_checksum_json = excluded.expected_checksum_json,
                verified_checksum = excluded.verified_checksum,
                updated_at = excluded.updated_at",
            params![
                rec.id,
                rec.url,
                rec.final_url,
                rec.referrer_page_url,
                rec.save_dir.to_string_lossy().as_ref(),
                rec.filename,
                rec.part_path.to_string_lossy().as_ref(),
                rec.final_path.to_string_lossy().as_ref(),
                total_size_i64,
                downloaded_i64,
                i32::from(rec.supports_range),
                rec.etag,
                rec.last_modified,
                rec.content_type,
                rec.status.as_str(),
                rec.error_message,
                headers_json,
                max_conns_i64,
                speed_limit_i64,
                expected_json,
                rec.verified_checksum,
                rec.created_at.to_rfc3339(),
                rec.updated_at.to_rfc3339(),
            ],
        )?;
        Ok(())
    }

    /// Atomically replaces all segment checkpoints and updates `downloaded_bytes` for a download.
    pub fn save_segments(
        &self,
        download_id: &str,
        segments: &[Segment],
        total_downloaded: u64,
    ) -> Result<()> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;

        tx.execute(
            "DELETE FROM segments WHERE download_id = ?1",
            params![download_id],
        )?;

        {
            let mut stmt = tx.prepare(
                "INSERT INTO segments (download_id, segment_id, start_offset, end_offset, downloaded, status)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;

            for seg in segments {
                let status_str = match seg.status {
                    SegmentStatus::Pending => "pending",
                    SegmentStatus::Active => "active",
                    SegmentStatus::Completed => "completed",
                };
                #[allow(clippy::cast_possible_wrap)]
                stmt.execute(params![
                    download_id,
                    i64::from(seg.id),
                    seg.start as i64,
                    seg.end as i64,
                    seg.downloaded as i64,
                    status_str,
                ])?;
            }
        }

        #[allow(clippy::cast_possible_wrap)]
        tx.execute(
            "UPDATE downloads SET downloaded_bytes = ?1, updated_at = ?2 WHERE id = ?3",
            params![
                total_downloaded as i64,
                Utc::now().to_rfc3339(),
                download_id
            ],
        )?;

        tx.commit()?;
        Ok(())
    }

    /// Loads a single download record by ID.
    pub fn get_download(&self, download_id: &str) -> Result<Option<DownloadRecord>> {
        let conn = self.lock_conn()?;
        let rec = conn
            .query_row(
                "SELECT id, url, final_url, referrer_page_url, save_dir, filename,
                        part_path, final_path, total_size, downloaded_bytes, supports_range,
                        etag, last_modified, content_type, status, error_message,
                        headers_json, max_connections, speed_limit_bps,
                        expected_checksum_json, verified_checksum, created_at, updated_at
                 FROM downloads WHERE id = ?1",
                params![download_id],
                row_to_download_record,
            )
            .optional()?;
        Ok(rec)
    }

    /// Lists all downloads ordered newest-first.
    pub fn list_downloads(&self) -> Result<Vec<DownloadRecord>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, url, final_url, referrer_page_url, save_dir, filename,
                    part_path, final_path, total_size, downloaded_bytes, supports_range,
                    etag, last_modified, content_type, status, error_message,
                    headers_json, max_connections, speed_limit_bps,
                    expected_checksum_json, verified_checksum, created_at, updated_at
             FROM downloads ORDER BY created_at DESC",
        )?;

        let rows = stmt.query_map([], row_to_download_record)?;
        let mut results = Vec::new();
        for row in rows {
            results.push(row?);
        }
        Ok(results)
    }

    /// Loads all saved segments for a download ordered by `segment_id`.
    pub fn load_segments(&self, download_id: &str) -> Result<Vec<Segment>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT segment_id, start_offset, end_offset, downloaded, status
             FROM segments WHERE download_id = ?1 ORDER BY segment_id ASC",
        )?;

        let rows = stmt.query_map(params![download_id], |row| {
            let id_i64: i64 = row.get(0)?;
            let start_i64: i64 = row.get(1)?;
            let end_i64: i64 = row.get(2)?;
            let downloaded_i64: i64 = row.get(3)?;
            let status_str: String = row.get(4)?;

            let status = match status_str.as_str() {
                "active" => SegmentStatus::Active,
                "completed" => SegmentStatus::Completed,
                _ => SegmentStatus::Pending,
            };

            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            Ok(Segment {
                id: id_i64 as u32,
                start: start_i64 as u64,
                end: end_i64 as u64,
                downloaded: downloaded_i64 as u64,
                in_flight: 0,
                status,
            })
        })?;

        let mut segments = Vec::new();
        for row in rows {
            segments.push(row?);
        }
        Ok(segments)
    }

    /// Updates a download's URL & headers (used by One-Click Smart Link Refresh on `403`/`410`).
    pub fn refresh_link(
        &self,
        download_id: &str,
        new_url: &str,
        new_headers: Option<&BTreeMap<String, String>>,
    ) -> Result<()> {
        let mut rec = self
            .get_download(download_id)?
            .ok_or_else(|| VayulynError::NotFound(download_id.to_string()))?;

        rec.url = new_url.to_string();
        rec.final_url = new_url.to_string();
        if let Some(h) = new_headers {
            rec.headers.clone_from(h);
        }
        rec.status = DownloadStatus::Paused;
        rec.error_message = None;
        rec.updated_at = Utc::now();
        self.upsert_download(&rec)
    }

    /// Removes a download and its segments from the database.
    pub fn delete_download(&self, download_id: &str) -> Result<()> {
        let conn = self.lock_conn()?;
        conn.execute("DELETE FROM downloads WHERE id = ?1", params![download_id])?;
        Ok(())
    }

    fn lock_conn(&self) -> Result<std::sync::MutexGuard<'_, Connection>> {
        self.conn.lock().map_err(|_| {
            VayulynError::Io(std::io::Error::other("SQLite connection mutex poisoned"))
        })
    }
}

fn row_to_download_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<DownloadRecord> {
    let total_size_opt: Option<i64> = row.get(8)?;
    let downloaded_i64: i64 = row.get(9)?;
    let supports_range_i32: i32 = row.get(10)?;
    let status_str: String = row.get(14)?;
    let headers_json: String = row.get(16)?;
    let max_conns_i64: i64 = row.get(17)?;
    let speed_limit_opt: Option<i64> = row.get(18)?;
    let expected_json_opt: Option<String> = row.get(19)?;
    let created_str: String = row.get(21)?;
    let updated_str: String = row.get(22)?;

    let headers = serde_json::from_str(&headers_json).unwrap_or_default();
    let expected_checksum = expected_json_opt
        .as_deref()
        .and_then(|j| serde_json::from_str(j).ok());
    let created_at = DateTime::parse_from_rfc3339(&created_str)
        .map_or_else(|_| Utc::now(), |dt| dt.with_timezone(&Utc));
    let updated_at = DateTime::parse_from_rfc3339(&updated_str)
        .map_or_else(|_| Utc::now(), |dt| dt.with_timezone(&Utc));

    #[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]
    Ok(DownloadRecord {
        id: row.get(0)?,
        url: row.get(1)?,
        final_url: row.get(2)?,
        referrer_page_url: row.get(3)?,
        save_dir: PathBuf::from(row.get::<_, String>(4)?),
        filename: row.get(5)?,
        part_path: PathBuf::from(row.get::<_, String>(6)?),
        final_path: PathBuf::from(row.get::<_, String>(7)?),
        total_size: total_size_opt.map(|v| v as u64),
        downloaded_bytes: downloaded_i64 as u64,
        supports_range: supports_range_i32 != 0,
        etag: row.get(11)?,
        last_modified: row.get(12)?,
        content_type: row.get(13)?,
        status: DownloadStatus::from_db_str(&status_str),
        error_message: row.get(15)?,
        headers,
        max_connections: (max_conns_i64 as usize).max(1),
        speed_limit_bps: speed_limit_opt.map(|v| v as u64),
        expected_checksum,
        verified_checksum: row.get(20)?,
        created_at,
        updated_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_status_serializes_link_expired_as_snake_case() {
        assert_eq!(
            serde_json::to_string(&DownloadStatus::LinkExpired).expect("serialize"),
            "\"link_expired\""
        );
        assert_eq!(
            serde_json::from_str::<DownloadStatus>("\"link_expired\"").expect("deserialize"),
            DownloadStatus::LinkExpired
        );
    }
}
