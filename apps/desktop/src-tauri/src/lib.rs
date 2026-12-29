//! Tauri v2 backend adapter bridging the React UI to `vayulyn-core`.

#![forbid(unsafe_code)]

mod companion;
mod diagnostics;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use diagnostics::{DiagnosticsLogger, LogEntry, LogLevel};
use serde::{Deserialize, Serialize};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use tokio::sync::Semaphore;
use vayulyn_core::{
    batch::{
        extract_and_expand_urls, extract_grabbed_batch as core_extract_grabbed_batch,
        extract_grabbed_links as core_extract_grabbed_links, GrabbedBatch, GrabbedLink,
        VerifiedLink,
    },
    check_internet_connectivity,
    dash::download_dash_stream,
    hls::download_hls_stream,
    hooks::{
        auto_sort_file, cancel_system_shutdown, detect_sidecars, download_ytdlp_media_streaming,
        extract_ffmpeg_binaries_from_zip, extract_zip_safe, hide_console_window, probe_ytdlp_media,
        remux_ts_to_mp4_if_available, schedule_system_shutdown, MediaCancelHandle,
        MediaExtractInfo, SidecarStatus,
    },
    is_transient_error_message,
    probe::validate_http_url,
    query_disk_space_async,
    sanitizer::sanitize_filename,
    validate_proxy_url, DiskSpaceInfo, DomainSession, DownloadEngine, DownloadEvent,
    DownloadProgress, DownloadRecord, DownloadRequest, DownloadStatus, DuplicatePolicy,
    EngineConfig, ExpectedChecksum, ProbeMetadata, Segment, WakeLockGuard,
};

const fn default_max_concurrent() -> usize {
    3
}
const fn default_max_conns() -> usize {
    8
}
const fn default_min_split_kib() -> u64 {
    512
}
const fn default_max_retries() -> u32 {
    6
}
const fn default_connect_timeout() -> u64 {
    20
}
const fn default_read_timeout() -> u64 {
    30
}
const fn default_true() -> bool {
    true
}
const fn default_max_auto_reconnect_cycles() -> u32 {
    5
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedSettings {
    #[serde(default)]
    default_download_dir: Option<String>,
    #[serde(default)]
    temp_download_dir: Option<String>,
    #[serde(default)]
    global_speed_limit_bps: Option<u64>,
    #[serde(default = "default_max_concurrent")]
    max_concurrent_downloads: usize,
    #[serde(default = "default_max_conns")]
    default_max_connections: usize,
    #[serde(default)]
    host_connection_limits: BTreeMap<String, usize>,
    #[serde(default = "default_true")]
    prefer_http1_for_segments: bool,
    #[serde(default = "default_true")]
    pre_download_on_dialog: bool,
    #[serde(default = "default_min_split_kib")]
    min_split_kib: u64,
    #[serde(default = "default_max_retries")]
    max_retries_per_segment: u32,
    #[serde(default = "default_connect_timeout")]
    connect_timeout_secs: u64,
    #[serde(default = "default_read_timeout")]
    read_timeout_secs: u64,
    #[serde(default)]
    auto_sort: bool,
    #[serde(default)]
    auto_extract_zip: bool,
    #[serde(default)]
    shutdown_on_complete: bool,
    #[serde(default)]
    proxy_url: Option<String>,
    #[serde(default = "default_true")]
    close_to_tray: bool,
    #[serde(default = "default_true")]
    confirm_delete: bool,
    #[serde(default = "default_true")]
    prevent_sleep: bool,
    #[serde(default = "default_true")]
    auto_retry_on_reconnect: bool,
    #[serde(default = "default_max_auto_reconnect_cycles")]
    max_auto_reconnect_cycles: u32,
}

impl Default for PersistedSettings {
    fn default() -> Self {
        let (def_final, def_temp) = detect_optimal_default_dirs();
        Self {
            default_download_dir: Some(def_final.to_string_lossy().into_owned()),
            temp_download_dir: Some(def_temp.to_string_lossy().into_owned()),
            global_speed_limit_bps: None,
            max_concurrent_downloads: default_max_concurrent(),
            default_max_connections: default_max_conns(),
            host_connection_limits: BTreeMap::new(),
            prefer_http1_for_segments: true,
            pre_download_on_dialog: true,
            min_split_kib: default_min_split_kib(),
            max_retries_per_segment: default_max_retries(),
            connect_timeout_secs: default_connect_timeout(),
            read_timeout_secs: default_read_timeout(),
            auto_sort: false,
            auto_extract_zip: false,
            shutdown_on_complete: false,
            proxy_url: None,
            close_to_tray: true,
            confirm_delete: true,
            prevent_sleep: true,
            auto_retry_on_reconnect: true,
            max_auto_reconnect_cycles: default_max_auto_reconnect_cycles(),
        }
    }
}

fn detect_optimal_default_dirs() -> (PathBuf, PathBuf) {
    #[cfg(target_os = "windows")]
    {
        let d_downloads = PathBuf::from(r"D:\Downloads");
        if d_downloads.is_dir() {
            return (d_downloads.clone(), d_downloads.join(".vayulyn-temp"));
        }
    }
    let fallback = dirs::download_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Vayulyn");
    let temp = fallback.join(".vayulyn-temp");
    (fallback, temp)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct SystemHealthStatus {
    online: bool,
    wake_lock_active: bool,
    pending_auto_retries: usize,
}

impl Default for SystemHealthStatus {
    fn default() -> Self {
        Self {
            online: true,
            wake_lock_active: false,
            pending_auto_retries: 0,
        }
    }
}

struct AutomationFlags {
    auto_sort: AtomicBool,
    auto_extract_zip: AtomicBool,
    shutdown_on_complete: AtomicBool,
}

#[derive(Clone)]
struct MediaJobSpec {
    url: String,
    format_spec: Option<String>,
    audio_only: bool,
    clip_range: Option<String>,
    save_dir: PathBuf,
}

struct ActiveMediaJob {
    dedup_key: String,
    cancel: MediaCancelHandle,
}

struct AppState {
    engine: DownloadEngine,
    local_bin_dir: PathBuf,
    settings_path: PathBuf,
    sessions_path: PathBuf,
    settings_lock: Arc<std::sync::Mutex<PersistedSettings>>,
    automation: Arc<AutomationFlags>,
    active_media: Arc<std::sync::Mutex<HashMap<String, ActiveMediaJob>>>,
    media_specs: Arc<std::sync::Mutex<HashMap<String, MediaJobSpec>>>,
    media_semaphore: Arc<Semaphore>,
    media_seq: AtomicU64,
    allow_exit: Arc<AtomicBool>,
    auto_retry_counts: Arc<std::sync::Mutex<HashMap<String, u32>>>,
    system_health: Arc<std::sync::Mutex<SystemHealthStatus>>,
    logger: DiagnosticsLogger,
}

#[derive(Debug, Serialize)]
struct EngineInfo {
    version: String,
    default_download_dir: String,
    temp_download_dir: String,
    database_path: String,
    log_file_path: String,
    global_speed_limit_bps: Option<u64>,
    max_concurrent_downloads: usize,
    default_max_connections: usize,
    host_connection_limits: BTreeMap<String, usize>,
    prefer_http1_for_segments: bool,
    pre_download_on_dialog: bool,
    min_split_kib: u64,
    max_retries_per_segment: u32,
    connect_timeout_secs: u64,
    read_timeout_secs: u64,
    auto_sort: bool,
    auto_extract_zip: bool,
    shutdown_on_complete: bool,
    proxy_url: Option<String>,
    close_to_tray: bool,
    confirm_delete: bool,
    prevent_sleep: bool,
    auto_retry_on_reconnect: bool,
    max_auto_reconnect_cycles: u32,
}

#[derive(Debug, Deserialize)]
struct EngineSettingsPayload {
    #[serde(default)]
    default_download_dir: Option<String>,
    #[serde(default)]
    temp_download_dir: Option<String>,
    global_speed_limit_bps: Option<u64>,
    max_concurrent_downloads: usize,
    default_max_connections: usize,
    #[serde(default)]
    host_connection_limits: BTreeMap<String, usize>,
    #[serde(default = "default_true")]
    prefer_http1_for_segments: bool,
    #[serde(default = "default_true")]
    pre_download_on_dialog: bool,
    min_split_kib: u64,
    max_retries_per_segment: u32,
    connect_timeout_secs: u64,
    read_timeout_secs: u64,
    auto_sort: bool,
    auto_extract_zip: bool,
    shutdown_on_complete: bool,
    proxy_url: Option<String>,
    #[serde(default = "default_true")]
    close_to_tray: bool,
    #[serde(default = "default_true")]
    confirm_delete: bool,
    #[serde(default = "default_true")]
    prevent_sleep: bool,
    #[serde(default = "default_true")]
    auto_retry_on_reconnect: bool,
    #[serde(default = "default_max_auto_reconnect_cycles")]
    max_auto_reconnect_cycles: u32,
}

#[derive(Debug, Deserialize)]
struct AddDownloadPayload {
    url: String,
    save_dir: Option<String>,
    filename: Option<String>,
    referrer_page_url: Option<String>,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    max_connections: Option<usize>,
    speed_limit_bps: Option<u64>,
    expected_checksum: Option<ExpectedChecksum>,
}

fn build_engine_info(state: &AppState) -> EngineInfo {
    let cfg = state.engine.config();
    let persisted = state
        .settings_lock
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    EngineInfo {
        version: env!("CARGO_PKG_VERSION").to_string(),
        default_download_dir: cfg.default_download_dir.to_string_lossy().into_owned(),
        temp_download_dir: cfg
            .temp_download_dir
            .as_deref()
            .unwrap_or(&cfg.default_download_dir)
            .to_string_lossy()
            .into_owned(),
        database_path: cfg.database_path.to_string_lossy().into_owned(),
        log_file_path: state.logger.log_file().to_string_lossy().into_owned(),
        global_speed_limit_bps: persisted.global_speed_limit_bps,
        max_concurrent_downloads: persisted.max_concurrent_downloads,
        default_max_connections: persisted.default_max_connections,
        host_connection_limits: persisted.host_connection_limits,
        prefer_http1_for_segments: persisted.prefer_http1_for_segments,
        pre_download_on_dialog: persisted.pre_download_on_dialog,
        min_split_kib: persisted.min_split_kib,
        max_retries_per_segment: persisted.max_retries_per_segment,
        connect_timeout_secs: persisted.connect_timeout_secs,
        read_timeout_secs: persisted.read_timeout_secs,
        auto_sort: state.automation.auto_sort.load(Ordering::Relaxed),
        auto_extract_zip: state.automation.auto_extract_zip.load(Ordering::Relaxed),
        shutdown_on_complete: state
            .automation
            .shutdown_on_complete
            .load(Ordering::Relaxed),
        proxy_url: persisted.proxy_url,
        close_to_tray: persisted.close_to_tray,
        confirm_delete: persisted.confirm_delete,
        prevent_sleep: persisted.prevent_sleep,
        auto_retry_on_reconnect: persisted.auto_retry_on_reconnect,
        max_auto_reconnect_cycles: persisted.max_auto_reconnect_cycles,
    }
}

#[tauri::command]
fn get_engine_info(state: State<'_, AppState>) -> EngineInfo {
    build_engine_info(&state)
}

#[tauri::command]
fn list_downloads(state: State<'_, AppState>) -> Result<Vec<DownloadRecord>, String> {
    state.engine.list_downloads().map_err(|e| e.to_string())
}

#[tauri::command]
fn get_segments(state: State<'_, AppState>, download_id: String) -> Result<Vec<Segment>, String> {
    state
        .engine
        .get_segments(&download_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn probe_url(
    state: State<'_, AppState>,
    url: String,
    headers: BTreeMap<String, String>,
) -> Result<ProbeMetadata, String> {
    state
        .engine
        .probe(&url, &headers)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn add_and_start_download(
    state: State<'_, AppState>,
    payload: AddDownloadPayload,
) -> Result<DownloadRecord, String> {
    let fallback_conns = state
        .settings_lock
        .lock()
        .map(|g| g.default_max_connections)
        .unwrap_or_else(|_| default_max_conns());
    let req = DownloadRequest {
        url: payload.url,
        save_dir: payload.save_dir.map(PathBuf::from),
        filename: payload.filename,
        referrer_page_url: payload.referrer_page_url,
        headers: payload.headers,
        max_connections: payload.max_connections.or(Some(fallback_conns)),
        speed_limit_bps: payload.speed_limit_bps,
        expected_checksum: payload.expected_checksum,
    };

    let rec = state
        .engine
        .add_download(req)
        .await
        .map_err(|e| e.to_string())?;
    state
        .engine
        .start_background(&rec.id)
        .map_err(|e| e.to_string())?;
    Ok(rec)
}

#[derive(Debug, Deserialize)]
struct BatchQueueItem {
    url: String,
    filename: Option<String>,
    content_length: Option<u64>,
    #[serde(default = "default_true")]
    supports_range: bool,
    referrer_page_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct BatchQueuePayload {
    items: Vec<BatchQueueItem>,
    save_dir: Option<String>,
    package_subfolder: Option<String>,
    max_concurrent_downloads: Option<usize>,
    max_connections_per_file: Option<usize>,
    speed_limit_bps_per_file: Option<u64>,
    #[serde(default)]
    duplicate_policy: DuplicatePolicy,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    start_immediately: bool,
}

#[tauri::command]
fn expand_batch_urls(raw_text: String) -> Vec<String> {
    extract_and_expand_urls(&raw_text)
}

#[tauri::command]
fn extract_grabbed_links(raw_text: String) -> Vec<GrabbedLink> {
    core_extract_grabbed_links(&raw_text)
}

#[tauri::command]
fn extract_grabbed_batch(raw_text: String) -> GrabbedBatch {
    core_extract_grabbed_batch(&raw_text)
}

#[tauri::command]
async fn verify_batch_urls(
    state: State<'_, AppState>,
    urls: Vec<String>,
    headers: Option<BTreeMap<String, String>>,
    resolve_hosters: Option<bool>,
) -> Result<Vec<VerifiedLink>, String> {
    let hdrs = headers.unwrap_or_default();
    let resolve = resolve_hosters.unwrap_or(true);
    state.logger.info(
        "batch",
        format!(
            "Verifying {} batch URL(s) (resolve_hosters={resolve})",
            urls.len()
        ),
    );
    let results = state
        .engine
        .verify_batch_urls(&urls, &hdrs, 6, resolve)
        .await;
    let online = results.iter().filter(|r| r.online).count();
    let resolved = results.iter().filter(|r| r.was_resolved).count();
    let captcha = results.iter().filter(|r| r.needs_browser).count();
    state.logger.info(
        "batch",
        format!(
            "Batch verification done: {online}/{} online ({resolved} resolved, {captcha} CAPTCHA/browser-check)",
            results.len()
        ),
    );
    Ok(results)
}

#[tauri::command]
async fn add_batch_downloads_pro(
    state: State<'_, AppState>,
    payload: BatchQueuePayload,
) -> Result<Vec<DownloadRecord>, String> {
    let fallback_conns = state
        .settings_lock
        .lock()
        .map(|g| g.default_max_connections)
        .unwrap_or_else(|_| default_max_conns());

    if let Some(max_c) = payload.max_concurrent_downloads {
        let clamped = max_c.clamp(1, 16);
        state.engine.set_max_concurrent_downloads(clamped);
        if let Ok(mut guard) = state.settings_lock.lock() {
            guard.max_concurrent_downloads = clamped;
            save_persisted_settings(&state.settings_path, &guard);
        }
    }

    let base_dir = payload
        .save_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(
            || state.engine.config().default_download_dir.clone(),
            PathBuf::from,
        );

    let target_dir = payload
        .package_subfolder
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or(base_dir.clone(), |sub| {
            base_dir.join(sanitize_filename(sub))
        });

    let conns = payload
        .max_connections_per_file
        .unwrap_or(fallback_conns)
        .clamp(1, 32);
    let speed_cap = payload.speed_limit_bps_per_file.filter(|&v| v > 0);

    state.logger.info(
        "batch",
        format!(
            "Queueing {} batch item(s) -> {} (max_concurrent={}, conns/file={}, dup={:?}, start={})",
            payload.items.len(),
            target_dir.display(),
            state.engine.max_concurrent_downloads(),
            conns,
            payload.duplicate_policy,
            payload.start_immediately
        ),
    );

    let mut added = Vec::with_capacity(payload.items.len());
    // Step 1: persist all records sequentially in exact order (`part01, part02, ...`).
    for item in payload.items {
        let req_headers = state.engine.headers_for_url(&item.url, &payload.headers);
        let req = DownloadRequest {
            url: item.url,
            save_dir: Some(target_dir.clone()),
            filename: item.filename.filter(|s| !s.trim().is_empty()),
            referrer_page_url: item.referrer_page_url,
            headers: req_headers,
            max_connections: Some(conns),
            speed_limit_bps: speed_cap,
            expected_checksum: None,
        };
        if let Ok(rec) = state
            .engine
            .queue_download_lazy(
                req,
                item.content_length,
                item.supports_range,
                payload.duplicate_policy,
            )
            .await
        {
            added.push(rec);
        }
    }
    // Step 2: synchronously enqueue strict FIFO tickets in exact `0..N` order.
    if payload.start_immediately {
        for rec in &added {
            if rec.status != DownloadStatus::Completed {
                let _ = state.engine.start_background(&rec.id);
            }
        }
    }

    Ok(added)
}

#[tauri::command]
async fn add_batch_downloads(
    state: State<'_, AppState>,
    urls: Vec<String>,
    save_dir: Option<String>,
    max_connections: Option<usize>,
    start_immediately: bool,
) -> Result<Vec<DownloadRecord>, String> {
    let items = urls
        .into_iter()
        .map(|url| BatchQueueItem {
            url,
            filename: None,
            content_length: None,
            supports_range: true,
            referrer_page_url: None,
        })
        .collect();
    add_batch_downloads_pro(
        state,
        BatchQueuePayload {
            items,
            save_dir,
            package_subfolder: None,
            max_concurrent_downloads: None,
            max_connections_per_file: max_connections,
            speed_limit_bps_per_file: None,
            duplicate_policy: DuplicatePolicy::Rename,
            headers: BTreeMap::new(),
            start_immediately,
        },
    )
    .await
}

#[tauri::command]
async fn download_stream_url(
    state: State<'_, AppState>,
    url: String,
    save_dir: Option<String>,
    filename: Option<String>,
    headers: BTreeMap<String, String>,
) -> Result<String, String> {
    let dir = save_dir
        .map(PathBuf::from)
        .unwrap_or_else(|| state.engine.config().default_download_dir.clone());
    let client = reqwest::Client::builder()
        .user_agent(&state.engine.config().user_agent)
        .build()
        .map_err(|e| e.to_string())?;

    let is_dash = url.to_ascii_lowercase().contains(".mpd");
    let saved = if is_dash {
        let name = filename.unwrap_or_else(|| "dash_stream.mp4".to_string());
        download_dash_stream(&client, &url, &headers, &dir, &name)
            .await
            .map_err(|e| e.to_string())?
    } else {
        let name = filename.unwrap_or_else(|| "hls_stream.ts".to_string());
        let ts_path = download_hls_stream(&client, &url, &headers, &dir, &name, 6)
            .await
            .map_err(|e| e.to_string())?;
        remux_ts_to_mp4_if_available(ts_path, Some(state.local_bin_dir.clone()))
            .await
            .map_err(|e| e.to_string())?
    };

    Ok(saved.to_string_lossy().into_owned())
}

#[tauri::command]
async fn pause_download(
    app: AppHandle,
    state: State<'_, AppState>,
    download_id: String,
) -> Result<(), String> {
    if download_id.starts_with("media-") {
        if let Ok(mut guard) = state.active_media.lock() {
            if let Some(job) = guard.remove(&download_id) {
                job.cancel.cancel();
            }
        }
        if let Ok(Some(mut rec)) = state.engine.get_download(&download_id) {
            rec.status = DownloadStatus::Paused;
            rec.error_message = None;
            rec.updated_at = chrono::Utc::now();
            let _ = state.engine.upsert_external_record(&rec);
        }
        let _ = app.emit(
            "vayulyn://event",
            DownloadEvent::StateChanged {
                download_id,
                status: DownloadStatus::Paused,
                error_message: None,
            },
        );
        return Ok(());
    }
    state
        .engine
        .pause(&download_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn resume_download(
    app: AppHandle,
    state: State<'_, AppState>,
    download_id: String,
) -> Result<(), String> {
    if let Ok(mut counts) = state.auto_retry_counts.lock() {
        counts.remove(&download_id);
    }
    if download_id.starts_with("media-") {
        let spec = state
            .media_specs
            .lock()
            .ok()
            .and_then(|g| g.get(&download_id).cloned())
            .or_else(|| {
                state
                    .engine
                    .get_download(&download_id)
                    .ok()
                    .flatten()
                    .map(|rec| MediaJobSpec {
                        url: rec.url,
                        format_spec: None,
                        audio_only: rec
                            .content_type
                            .as_deref()
                            .is_some_and(|c| c.starts_with("audio/")),
                        clip_range: None,
                        save_dir: rec.save_dir,
                    })
            })
            .ok_or_else(|| "Media job metadata not found for retry.".to_string())?;
        state.logger.info(
            "ytdlp",
            format!("Retrying media download {download_id}: {}", spec.url),
        );
        spawn_media_worker(app, &state, download_id, spec)?;
        return Ok(());
    }
    state
        .engine
        .start_background(&download_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn start_all_queued(state: State<'_, AppState>) -> Result<usize, String> {
    let list = state.engine.list_downloads().map_err(|e| e.to_string())?;
    let mut started = 0usize;
    // `list_downloads()` returns newest first; reverse so oldest queued/paused items
    // receive FIFO tickets first (`part01 -> part02 -> part03...`).
    for rec in list.into_iter().rev() {
        if !rec.id.starts_with("media-")
            && matches!(rec.status, DownloadStatus::Queued | DownloadStatus::Paused)
        {
            if let Ok(mut counts) = state.auto_retry_counts.lock() {
                counts.remove(&rec.id);
            }
            if state.engine.start_background(&rec.id).is_ok() {
                started += 1;
            }
        }
    }
    state.logger.info(
        "engine",
        format!("Manual Resume All queued {started} download(s)"),
    );
    Ok(started)
}

#[tauri::command]
async fn retry_all_failed(state: State<'_, AppState>) -> Result<usize, String> {
    let list = state.engine.list_downloads().map_err(|e| e.to_string())?;
    let mut retried = 0usize;
    if let Ok(mut counts) = state.auto_retry_counts.lock() {
        for rec in &list {
            if rec.status == DownloadStatus::Failed {
                counts.remove(&rec.id);
            }
        }
    }
    // Reverse newest-first DB order so failed batches retry in chronological FIFO order.
    for rec in list.into_iter().rev() {
        if !rec.id.starts_with("media-")
            && rec.status == DownloadStatus::Failed
            && state.engine.start_background(&rec.id).is_ok()
        {
            retried += 1;
        }
    }
    state.logger.info(
        "engine",
        format!("Manual Retry All Failed queued {retried} download(s)"),
    );
    Ok(retried)
}

#[tauri::command]
async fn pause_all_active(app: AppHandle, state: State<'_, AppState>) -> Result<usize, String> {
    let core_paused = state.engine.pause_all().await;
    let media_ids: Vec<String> = if let Ok(mut guard) = state.active_media.lock() {
        let entries: Vec<(String, ActiveMediaJob)> = guard.drain().collect();
        entries
            .into_iter()
            .map(|(id, job)| {
                job.cancel.cancel();
                id
            })
            .collect()
    } else {
        Vec::new()
    };
    for id in &media_ids {
        if let Ok(Some(mut rec)) = state.engine.get_download(id) {
            rec.status = DownloadStatus::Paused;
            rec.error_message = None;
            rec.updated_at = chrono::Utc::now();
            let _ = state.engine.upsert_external_record(&rec);
        }
        let _ = app.emit(
            "vayulyn://event",
            DownloadEvent::StateChanged {
                download_id: id.clone(),
                status: DownloadStatus::Paused,
                error_message: None,
            },
        );
    }
    Ok(core_paused + media_ids.len())
}

#[tauri::command]
async fn check_disk_space(
    state: State<'_, AppState>,
    path: Option<String>,
) -> Result<Option<DiskSpaceInfo>, String> {
    let target = path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(|| state.engine.config().default_download_dir, PathBuf::from);
    Ok(query_disk_space_async(target).await)
}

#[tauri::command]
fn check_duplicate_url(
    state: State<'_, AppState>,
    url: String,
) -> Result<Option<DownloadRecord>, String> {
    state
        .engine
        .find_active_duplicate(&url)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn hide_to_tray(app: AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.hide();
    }
}

#[tauri::command]
fn safe_quit_app(app: AppHandle) {
    perform_safe_quit(app);
}

#[tauri::command]
fn cancel_shutdown_command(state: State<'_, AppState>) -> EngineInfo {
    state
        .automation
        .shutdown_on_complete
        .store(false, Ordering::Relaxed);
    let _ = cancel_system_shutdown();
    if let Ok(mut guard) = state.settings_lock.lock() {
        guard.shutdown_on_complete = false;
        save_persisted_settings(&state.settings_path, &guard);
    }
    state
        .logger
        .info("system", "Auto-shutdown disarmed / cancelled by user");
    build_engine_info(&state)
}

#[tauri::command]
fn get_system_health(state: State<'_, AppState>) -> SystemHealthStatus {
    state
        .system_health
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

#[tauri::command]
fn open_url_in_browser(url: String) -> Result<(), String> {
    let parsed = validate_http_url(url.trim()).map_err(|e| e.to_string())?;
    let clean = parsed.to_string();
    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("rundll32");
        cmd.args(["url.dll,FileProtocolHandler", &clean]);
        hide_console_window(&mut cmd);
        cmd.spawn().map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "linux")]
    {
        Command::new("xdg-open")
            .arg(&clean)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(&clean)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn list_domain_sessions(state: State<'_, AppState>) -> Vec<DomainSession> {
    state.engine.list_domain_sessions()
}

#[tauri::command]
fn save_domain_session(
    app: AppHandle,
    state: State<'_, AppState>,
    host: String,
    cookie: String,
    user_agent: Option<String>,
    referer: Option<String>,
) -> Result<Vec<DomainSession>, String> {
    let clean_host = host.trim().to_string();
    if clean_host.is_empty() {
        return Err("Host/domain cannot be empty.".to_string());
    }
    let mut headers = BTreeMap::new();
    let trimmed_cookie = cookie.trim();
    if !trimmed_cookie.is_empty() {
        headers.insert("Cookie".to_string(), trimmed_cookie.to_string());
    }
    if let Some(ua) = user_agent.filter(|s| !s.trim().is_empty()) {
        headers.insert("User-Agent".to_string(), ua.trim().to_string());
    }
    if let Some(r) = referer.filter(|s| !s.trim().is_empty()) {
        headers.insert("Referer".to_string(), r.trim().to_string());
    }
    if headers.is_empty() {
        return Err("Provide at least a Cookie or User-Agent value.".to_string());
    }
    state.engine.set_domain_session(&clean_host, headers);
    let list = state.engine.list_domain_sessions();
    companion::save_domain_sessions(&state.sessions_path, &list);
    state
        .logger
        .info("session", format!("Saved manual session headers for {clean_host}"));
    let _ = app.emit(
        "vayulyn://session-synced",
        serde_json::json!({ "host": clean_host, "cookie_count": trimmed_cookie.split(';').filter(|p| !p.trim().is_empty()).count() }),
    );
    Ok(list)
}

#[tauri::command]
fn remove_domain_session(state: State<'_, AppState>, host: String) -> Vec<DomainSession> {
    state.engine.remove_domain_session(&host);
    let list = state.engine.list_domain_sessions();
    companion::save_domain_sessions(&state.sessions_path, &list);
    list
}

#[tauri::command]
async fn browse_folder(initial_dir: Option<String>) -> Result<Option<String>, String> {
    tokio::task::spawn_blocking(move || {
        #[cfg(target_os = "windows")]
        {
            let init = initial_dir
                .unwrap_or_default()
                .replace('\'', "''");
            let script = format!(
                "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.FolderBrowserDialog; $d.Description = 'Select Vayulyn Download Folder'; $d.ShowNewFolderButton = $true; if ('{init}' -ne '' -and (Test-Path '{init}')) {{ $d.SelectedPath = '{init}' }}; if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {{ Write-Output $d.SelectedPath }}"
            );
            let mut cmd = Command::new("powershell");
            cmd.args(["-Sta", "-NoProfile", "-NonInteractive", "-Command", &script]);
            hide_console_window(&mut cmd);
            let out = cmd.output().map_err(|e| e.to_string())?;
            let chosen = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if chosen.is_empty() {
                Ok(None)
            } else {
                Ok(Some(chosen))
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = initial_dir;
            Ok(None)
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn prestart_intercept_download(
    state: State<'_, AppState>,
    payload: AddDownloadPayload,
) -> Result<DownloadRecord, String> {
    let fallback_conns = state
        .settings_lock
        .lock()
        .map(|g| g.default_max_connections)
        .unwrap_or_else(|_| default_max_conns());
    let req = DownloadRequest {
        url: payload.url,
        save_dir: payload.save_dir.map(PathBuf::from),
        filename: payload.filename,
        referrer_page_url: payload.referrer_page_url,
        headers: payload.headers,
        max_connections: payload.max_connections.or(Some(fallback_conns)),
        speed_limit_bps: payload.speed_limit_bps,
        expected_checksum: payload.expected_checksum,
    };
    let rec = state
        .engine
        .add_download(req)
        .await
        .map_err(|e| e.to_string())?;
    state
        .engine
        .start_background(&rec.id)
        .map_err(|e| e.to_string())?;
    Ok(rec)
}

#[tauri::command]
async fn commit_intercept_download(
    state: State<'_, AppState>,
    download_id: String,
    save_dir: String,
    filename: String,
    start_now: bool,
) -> Result<DownloadRecord, String> {
    let rec = state
        .engine
        .update_destination(&download_id, PathBuf::from(save_dir.trim()), filename)
        .await
        .map_err(|e| e.to_string())?;
    if !start_now && rec.status != DownloadStatus::Completed {
        let _ = state.engine.pause(&download_id).await;
    }
    Ok(rec)
}

#[tauri::command]
async fn cancel_intercept_download(
    state: State<'_, AppState>,
    download_id: String,
) -> Result<(), String> {
    state
        .engine
        .delete_download(&download_id, true)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn delete_downloads_bulk(
    app: AppHandle,
    state: State<'_, AppState>,
    download_ids: Vec<String>,
    delete_files: bool,
) -> Result<usize, String> {
    let mut removed = 0usize;
    for id in download_ids {
        if let Ok(mut counts) = state.auto_retry_counts.lock() {
            counts.remove(&id);
        }
        if id.starts_with("media-") {
            if let Ok(mut guard) = state.active_media.lock() {
                if let Some(job) = guard.remove(&id) {
                    job.cancel.cancel();
                }
            }
            if let Ok(mut specs) = state.media_specs.lock() {
                specs.remove(&id);
            }
            if delete_files {
                if let Ok(Some(rec)) = state.engine.get_download(&id) {
                    let _ = std::fs::remove_file(&rec.final_path);
                }
            }
            let _ = state.engine.delete_record_only(&id);
            let _ = app.emit("vayulyn://event", DownloadEvent::Removed { download_id: id });
            removed += 1;
        } else if state.engine.delete_download(&id, delete_files).await.is_ok() {
            removed += 1;
        }
    }
    state.logger.info(
        "engine",
        format!("Bulk removed {removed} download(s) (delete_files={delete_files})"),
    );
    Ok(removed)
}

#[tauri::command]
async fn pause_downloads_bulk(
    app: AppHandle,
    state: State<'_, AppState>,
    download_ids: Vec<String>,
) -> Result<usize, String> {
    let mut count = 0usize;
    for id in download_ids {
        if id.starts_with("media-") {
            if let Ok(mut guard) = state.active_media.lock() {
                if let Some(job) = guard.remove(&id) {
                    job.cancel.cancel();
                    count += 1;
                }
            }
            let _ = app.emit(
                "vayulyn://event",
                DownloadEvent::StateChanged {
                    download_id: id,
                    status: DownloadStatus::Paused,
                    error_message: None,
                },
            );
        } else if state.engine.pause(&id).await.is_ok() {
            count += 1;
        }
    }
    Ok(count)
}

#[tauri::command]
async fn resume_downloads_bulk(
    state: State<'_, AppState>,
    download_ids: Vec<String>,
) -> Result<usize, String> {
    let mut count = 0usize;
    for id in download_ids {
        if let Ok(mut counts) = state.auto_retry_counts.lock() {
            counts.remove(&id);
        }
        if !id.starts_with("media-") && state.engine.start_background(&id).is_ok() {
            count += 1;
        }
    }
    Ok(count)
}

#[tauri::command]
async fn redownload_item(
    state: State<'_, AppState>,
    download_id: String,
) -> Result<DownloadRecord, String> {
    state
        .engine
        .redownload(&download_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn refresh_download_link(
    state: State<'_, AppState>,
    download_id: String,
    new_url: String,
) -> Result<(), String> {
    state
        .engine
        .refresh_link(&download_id, &new_url, None)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn delete_download(
    app: AppHandle,
    state: State<'_, AppState>,
    download_id: String,
    delete_files: bool,
) -> Result<(), String> {
    if let Ok(mut counts) = state.auto_retry_counts.lock() {
        counts.remove(&download_id);
    }
    if download_id.starts_with("media-") {
        if let Ok(mut guard) = state.active_media.lock() {
            if let Some(job) = guard.remove(&download_id) {
                job.cancel.cancel();
            }
        }
        if let Ok(mut specs) = state.media_specs.lock() {
            specs.remove(&download_id);
        }
        if delete_files {
            if let Ok(Some(rec)) = state.engine.get_download(&download_id) {
                let _ = std::fs::remove_file(&rec.final_path);
            }
        }
        let _ = state.engine.delete_record_only(&download_id);
        state
            .logger
            .info("ytdlp", format!("Removed media download {download_id}"));
        let _ = app.emit("vayulyn://event", DownloadEvent::Removed { download_id });
        return Ok(());
    }
    state
        .engine
        .delete_download(&download_id, delete_files)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn set_global_speed_limit(state: State<'_, AppState>, limit_bps: Option<u64>) {
    state.engine.set_global_speed_limit(limit_bps);
    if let Ok(mut guard) = state.settings_lock.lock() {
        guard.global_speed_limit_bps = limit_bps;
        save_persisted_settings(&state.settings_path, &guard);
    }
}

#[tauri::command]
fn set_automation_flags(
    state: State<'_, AppState>,
    auto_sort: bool,
    auto_extract_zip: bool,
    shutdown_on_complete: bool,
    proxy_url: Option<String>,
) {
    state
        .automation
        .auto_sort
        .store(auto_sort, Ordering::Relaxed);
    state
        .automation
        .auto_extract_zip
        .store(auto_extract_zip, Ordering::Relaxed);
    state
        .automation
        .shutdown_on_complete
        .store(shutdown_on_complete, Ordering::Relaxed);
    if !shutdown_on_complete {
        let _ = cancel_system_shutdown();
    }
    if let Ok(mut guard) = state.settings_lock.lock() {
        guard.auto_sort = auto_sort;
        guard.auto_extract_zip = auto_extract_zip;
        guard.shutdown_on_complete = shutdown_on_complete;
        guard.proxy_url = proxy_url.filter(|s| !s.trim().is_empty());
        save_persisted_settings(&state.settings_path, &guard);
    }
}

#[tauri::command]
fn update_engine_settings(
    state: State<'_, AppState>,
    payload: EngineSettingsPayload,
) -> Result<EngineInfo, String> {
    let trimmed_proxy = payload.proxy_url.filter(|s| !s.trim().is_empty());
    if let Some(ref raw) = trimmed_proxy {
        validate_proxy_url(raw).map_err(|e| e.to_string())?;
    }

    let (def_final, def_temp) = detect_optimal_default_dirs();
    let final_dir = payload
        .default_download_dir
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| def_final.to_string_lossy().into_owned());
    let temp_dir = payload
        .temp_download_dir
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| def_temp.to_string_lossy().into_owned());
    let host_limits: BTreeMap<String, usize> = payload
        .host_connection_limits
        .into_iter()
        .filter(|(k, _)| !k.trim().is_empty())
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.clamp(1, 32)))
        .collect();

    let clean = PersistedSettings {
        default_download_dir: Some(final_dir.clone()),
        temp_download_dir: Some(temp_dir.clone()),
        global_speed_limit_bps: payload.global_speed_limit_bps.filter(|&v| v > 0),
        max_concurrent_downloads: payload.max_concurrent_downloads.clamp(1, 16),
        default_max_connections: payload.default_max_connections.clamp(1, 32),
        host_connection_limits: host_limits.clone(),
        prefer_http1_for_segments: payload.prefer_http1_for_segments,
        pre_download_on_dialog: payload.pre_download_on_dialog,
        min_split_kib: payload.min_split_kib.clamp(64, 16_384),
        max_retries_per_segment: payload.max_retries_per_segment.clamp(0, 30),
        connect_timeout_secs: payload.connect_timeout_secs.clamp(5, 120),
        read_timeout_secs: payload.read_timeout_secs.clamp(5, 300),
        auto_sort: payload.auto_sort,
        auto_extract_zip: payload.auto_extract_zip,
        shutdown_on_complete: payload.shutdown_on_complete,
        proxy_url: trimmed_proxy,
        close_to_tray: payload.close_to_tray,
        confirm_delete: payload.confirm_delete,
        prevent_sleep: payload.prevent_sleep,
        auto_retry_on_reconnect: payload.auto_retry_on_reconnect,
        max_auto_reconnect_cycles: payload.max_auto_reconnect_cycles.clamp(0, 20),
    };

    state
        .engine
        .update_runtime_config(|cfg| {
            cfg.default_download_dir = PathBuf::from(&final_dir);
            cfg.temp_download_dir = Some(PathBuf::from(&temp_dir));
            cfg.global_speed_limit_bps = clean.global_speed_limit_bps;
            cfg.max_concurrent_downloads = clean.max_concurrent_downloads;
            cfg.default_max_connections = clean.default_max_connections;
            cfg.host_connection_limits = host_limits;
            cfg.prefer_http1_for_segments = clean.prefer_http1_for_segments;
            cfg.min_split_bytes = clean.min_split_kib * 1024;
            cfg.max_retries_per_segment = clean.max_retries_per_segment;
            cfg.connect_timeout_secs = clean.connect_timeout_secs;
            cfg.read_timeout_secs = clean.read_timeout_secs;
            cfg.proxy_url.clone_from(&clean.proxy_url);
        })
        .map_err(|e| e.to_string())?;

    state
        .automation
        .auto_sort
        .store(clean.auto_sort, Ordering::Relaxed);
    state
        .automation
        .auto_extract_zip
        .store(clean.auto_extract_zip, Ordering::Relaxed);
    state
        .automation
        .shutdown_on_complete
        .store(clean.shutdown_on_complete, Ordering::Relaxed);
    if !clean.shutdown_on_complete {
        let _ = cancel_system_shutdown();
    }

    if let Ok(mut guard) = state.settings_lock.lock() {
        *guard = clean;
        save_persisted_settings(&state.settings_path, &guard);
    }
    state.logger.info(
        "engine",
        "Engine settings updated & hot-reloaded without restart",
    );
    Ok(build_engine_info(&state))
}

#[tauri::command]
fn set_max_concurrent_downloads(state: State<'_, AppState>, max_concurrent: usize) -> EngineInfo {
    let clamped = max_concurrent.clamp(1, 16);
    state.engine.set_max_concurrent_downloads(clamped);
    if let Ok(mut guard) = state.settings_lock.lock() {
        guard.max_concurrent_downloads = clamped;
        save_persisted_settings(&state.settings_path, &guard);
    }
    state.logger.info(
        "engine",
        format!("Updated live max concurrent downloads to {clamped}"),
    );
    build_engine_info(&state)
}

#[tauri::command]
fn reset_optimal_settings(state: State<'_, AppState>) -> EngineInfo {
    let optimal = PersistedSettings::default();
    let _ = state.engine.update_runtime_config(|cfg| {
        cfg.global_speed_limit_bps = optimal.global_speed_limit_bps;
        cfg.max_concurrent_downloads = optimal.max_concurrent_downloads;
        cfg.default_max_connections = optimal.default_max_connections;
        cfg.min_split_bytes = optimal.min_split_kib * 1024;
        cfg.max_retries_per_segment = optimal.max_retries_per_segment;
        cfg.connect_timeout_secs = optimal.connect_timeout_secs;
        cfg.read_timeout_secs = optimal.read_timeout_secs;
        cfg.proxy_url = None;
    });
    state
        .automation
        .auto_sort
        .store(optimal.auto_sort, Ordering::Relaxed);
    state
        .automation
        .auto_extract_zip
        .store(optimal.auto_extract_zip, Ordering::Relaxed);
    state
        .automation
        .shutdown_on_complete
        .store(optimal.shutdown_on_complete, Ordering::Relaxed);
    let _ = cancel_system_shutdown();
    if let Ok(mut guard) = state.settings_lock.lock() {
        *guard = optimal;
        save_persisted_settings(&state.settings_path, &guard);
    }
    build_engine_info(&state)
}

#[tauri::command]
fn get_sidecar_status(state: State<'_, AppState>) -> SidecarStatus {
    detect_sidecars(Some(&state.local_bin_dir))
}

#[tauri::command]
async fn install_ytdlp_sidecar(state: State<'_, AppState>) -> Result<SidecarStatus, String> {
    #[cfg(windows)]
    let (url, fname) = (
        "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe",
        "yt-dlp.exe",
    );
    #[cfg(not(windows))]
    let (url, fname) = (
        "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp",
        "yt-dlp",
    );

    state
        .logger
        .info("system", format!("Installing official yt-dlp from {url}"));
    let target_bin = state.local_bin_dir.join(fname);
    if target_bin.exists() {
        let _ = std::fs::remove_file(&target_bin);
    }

    let mut req = DownloadRequest::new(url);
    req.save_dir = Some(state.local_bin_dir.clone());
    req.filename = Some(fname.to_string());
    if let Err(err) = state.engine.download_now(req).await {
        state
            .logger
            .error("system", "Failed to install yt-dlp", Some(err.to_string()));
        return Err(err.to_string());
    }

    let status = detect_sidecars(Some(&state.local_bin_dir));
    state.logger.info(
        "system",
        format!("yt-dlp installed cleanly: {:?}", status.ytdlp_path),
    );
    Ok(status)
}

#[tauri::command]
async fn install_ffmpeg_sidecar(state: State<'_, AppState>) -> Result<SidecarStatus, String> {
    #[cfg(windows)]
    let url = "https://github.com/yt-dlp/FFmpeg-Builds/releases/latest/download/ffmpeg-master-latest-win64-gpl.zip";
    #[cfg(not(windows))]
    return Err("Auto-install FFmpeg is currently Windows-only; install via your system package manager (apt/brew).".to_string());

    #[cfg(windows)]
    {
        state.logger.info(
            "system",
            format!("Downloading official yt-dlp FFmpeg build from {url}"),
        );
        let zip_name = "ffmpeg-master-latest-win64-gpl.zip";
        let zip_path = state.local_bin_dir.join(zip_name);
        if zip_path.exists() {
            let _ = std::fs::remove_file(&zip_path);
        }

        let mut req = DownloadRequest::new(url);
        req.save_dir = Some(state.local_bin_dir.clone());
        req.filename = Some(zip_name.to_string());
        let downloaded = match state.engine.download_now(req).await {
            Ok(rec) => rec.final_path,
            Err(err) => {
                state.logger.error(
                    "system",
                    "Failed to download FFmpeg archive",
                    Some(err.to_string()),
                );
                return Err(err.to_string());
            }
        };

        state.logger.info(
            "system",
            "Extracting ffmpeg.exe & ffprobe.exe into Vayulyn bin...",
        );
        if let Err(err) =
            extract_ffmpeg_binaries_from_zip(downloaded, state.local_bin_dir.clone()).await
        {
            state.logger.error(
                "system",
                "Failed to extract FFmpeg archive",
                Some(err.to_string()),
            );
            return Err(err.to_string());
        }

        let status = detect_sidecars(Some(&state.local_bin_dir));
        state.logger.info(
            "system",
            format!("FFmpeg installed cleanly: {:?}", status.ffmpeg_path),
        );
        Ok(status)
    }
}

#[tauri::command]
async fn probe_media_ytdlp(
    state: State<'_, AppState>,
    url: String,
) -> Result<MediaExtractInfo, String> {
    state
        .logger
        .info("ytdlp", format!("Probing media URL: {url}"));
    match probe_ytdlp_media(url.clone(), Some(state.local_bin_dir.clone())).await {
        Ok(info) => {
            state.logger.info(
                "ytdlp",
                format!(
                    "Probed '{}' ({} formats, {} playlist entries)",
                    info.title,
                    info.formats.len(),
                    info.playlist_entries.len()
                ),
            );
            Ok(info)
        }
        Err(err) => {
            state.logger.error(
                "ytdlp",
                format!("Media probe failed for {url}"),
                Some(err.to_string()),
            );
            Err(err.to_string())
        }
    }
}

fn spawn_media_worker(
    app: AppHandle,
    state: &AppState,
    dl_id: String,
    spec: MediaJobSpec,
) -> Result<(), String> {
    let dedup_key = format!(
        "{}|{}|{}|{}",
        spec.url,
        spec.format_spec.as_deref().unwrap_or("").trim(),
        spec.audio_only,
        spec.clip_range.as_deref().unwrap_or("").trim()
    );
    let cancel_handle = MediaCancelHandle::new();

    {
        let mut guard = state
            .active_media
            .lock()
            .map_err(|_| "active media registry lock poisoned".to_string())?;
        if guard.values().any(|j| j.dedup_key == dedup_key) {
            state.logger.warn(
                "ytdlp",
                format!("Blocked duplicate media download request: {}", spec.url),
                None,
            );
            return Err("This video is already downloading or queued.".to_string());
        }
        guard.insert(
            dl_id.clone(),
            ActiveMediaJob {
                dedup_key,
                cancel: cancel_handle.clone(),
            },
        );
    }

    let local_bin = state.local_bin_dir.clone();
    let emit_id = dl_id;
    let active_media = Arc::clone(&state.active_media);
    let media_sem = Arc::clone(&state.media_semaphore);
    let media_engine = state.engine.clone();
    let logger = state.logger.clone();

    let sidecars = detect_sidecars(Some(&local_bin));
    logger.info(
        "ytdlp",
        format!(
            "Queued media job {emit_id}: url={} format={:?} audio_only={} clip={:?} ffmpeg={}",
            spec.url, spec.format_spec, spec.audio_only, spec.clip_range, sidecars.ffmpeg_available
        ),
    );

    tauri::async_runtime::spawn(async move {
        let Ok(_permit) = media_sem.acquire_owned().await else {
            return;
        };

        if cancel_handle.is_cancelled() {
            if let Ok(mut guard) = active_media.lock() {
                guard.remove(&emit_id);
            }
            return;
        }

        let _ = app.emit(
            "vayulyn://event",
            DownloadEvent::StateChanged {
                download_id: emit_id.clone(),
                status: DownloadStatus::Downloading,
                error_message: None,
            },
        );

        let app_prog = app.clone();
        let prog_id = emit_id.clone();
        let started = Instant::now();
        let peak_speed = Arc::new(AtomicU64::new(0));
        let peak_ref = Arc::clone(&peak_speed);
        let result = download_ytdlp_media_streaming(
            spec.url.clone(),
            spec.format_spec,
            spec.audio_only,
            spec.clip_range,
            spec.save_dir,
            Some(local_bin),
            Some(cancel_handle.clone()),
            move |p| {
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    clippy::cast_precision_loss
                )]
                let downloaded = p
                    .total_bytes
                    .map_or(0, |t| ((t as f64) * (p.percent / 100.0)) as u64);
                let elapsed_f = started.elapsed().as_secs_f64();
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    clippy::cast_precision_loss
                )]
                let avg_speed_bps = if elapsed_f > 0.1 {
                    ((downloaded as f64) / elapsed_f) as u64
                } else {
                    p.speed_bps
                };
                let peak_bps = peak_ref
                    .fetch_max(p.speed_bps, Ordering::Relaxed)
                    .max(p.speed_bps);
                let _ = app_prog.emit(
                    "vayulyn://event",
                    DownloadEvent::Progress(DownloadProgress {
                        download_id: prog_id.clone(),
                        downloaded_bytes: downloaded,
                        total_size: p.total_bytes,
                        speed_bps: p.speed_bps,
                        raw_speed_bps: p.speed_bps,
                        avg_speed_bps,
                        peak_speed_bps: peak_bps,
                        elapsed_secs: started.elapsed().as_secs(),
                        retry_count: 0,
                        eta_secs: p.eta_secs,
                        active_connections: 1,
                        segments: Vec::new(),
                    }),
                );
            },
        )
        .await;

        if let Ok(mut guard) = active_media.lock() {
            guard.remove(&emit_id);
        }

        if cancel_handle.is_cancelled() {
            logger.info("ytdlp", format!("Media job {emit_id} cancelled by user"));
            return;
        }

        match result {
            Ok(final_path) => {
                logger.info(
                    "ytdlp",
                    format!(
                        "Completed media job {emit_id} in {}s -> {}",
                        started.elapsed().as_secs(),
                        final_path.display()
                    ),
                );
                if let Ok(Some(mut rec)) = media_engine.get_download(&emit_id) {
                    rec.status = DownloadStatus::Completed;
                    rec.final_path.clone_from(&final_path);
                    rec.part_path.clone_from(&final_path);
                    if let Ok(meta) = std::fs::metadata(&final_path) {
                        rec.total_size = Some(meta.len());
                        rec.downloaded_bytes = meta.len();
                    }
                    rec.error_message = None;
                    rec.updated_at = chrono::Utc::now();
                    let _ = media_engine.upsert_external_record(&rec);
                }
                let _ = app.emit(
                    "vayulyn://event",
                    DownloadEvent::Completed {
                        download_id: emit_id,
                        final_path,
                        verified_checksum: None,
                    },
                );
            }
            Err(err) => {
                logger.error(
                    "ytdlp",
                    format!("Media job {emit_id} failed for {}", spec.url),
                    Some(err.to_string()),
                );
                if let Ok(Some(mut rec)) = media_engine.get_download(&emit_id) {
                    rec.status = DownloadStatus::Failed;
                    rec.error_message = Some(err.to_string());
                    rec.updated_at = chrono::Utc::now();
                    let _ = media_engine.upsert_external_record(&rec);
                }
                let _ = app.emit(
                    "vayulyn://event",
                    DownloadEvent::StateChanged {
                        download_id: emit_id,
                        status: DownloadStatus::Failed,
                        error_message: Some(err.to_string()),
                    },
                );
            }
        }
    });

    Ok(())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn download_media_ytdlp(
    app: AppHandle,
    state: State<'_, AppState>,
    url: String,
    title: Option<String>,
    format_spec: Option<String>,
    audio_only: bool,
    clip_range: Option<String>,
    save_dir: Option<String>,
) -> Result<String, String> {
    let normalized_url = url.trim().to_string();
    let seq = state.media_seq.fetch_add(1, Ordering::Relaxed) + 1;
    let dl_id = format!(
        "media-{}-{seq}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis())
    );

    let dir = save_dir
        .map(PathBuf::from)
        .unwrap_or_else(|| state.engine.config().default_download_dir.clone());
    let spec = MediaJobSpec {
        url: normalized_url.clone(),
        format_spec,
        audio_only,
        clip_range: clip_range.clone(),
        save_dir: dir.clone(),
    };

    // Check dedup & spawn worker BEFORE emitting Added so duplicate calls never add ghost rows.
    spawn_media_worker(app.clone(), &state, dl_id.clone(), spec.clone())?;
    if let Ok(mut specs) = state.media_specs.lock() {
        specs.insert(dl_id.clone(), spec);
    }

    let display_ext = if audio_only { "mp3" } else { "mp4" };
    let clip_suffix = clip_range
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|r| format!(" [{}]", r.replace(':', "-")))
        .unwrap_or_default();
    let safe_title = sanitize_filename(
        &title
            .filter(|s| !s.trim().is_empty())
            .map(|t| format!("{t}{clip_suffix}"))
            .unwrap_or_else(|| format!("video{clip_suffix}.{display_ext}")),
    );
    let now = chrono::Utc::now();
    let initial_path = dir.join(&safe_title);

    let initial_rec = DownloadRecord {
        id: dl_id.clone(),
        url: normalized_url.clone(),
        final_url: normalized_url.clone(),
        referrer_page_url: Some(normalized_url),
        save_dir: dir,
        filename: safe_title,
        part_path: initial_path.clone(),
        final_path: initial_path,
        total_size: None,
        downloaded_bytes: 0,
        supports_range: true,
        etag: None,
        last_modified: None,
        content_type: Some(if audio_only {
            "audio/mpeg".to_string()
        } else {
            "video/mp4".to_string()
        }),
        status: DownloadStatus::Queued,
        error_message: None,
        headers: BTreeMap::new(),
        max_connections: 1,
        speed_limit_bps: None,
        expected_checksum: None,
        verified_checksum: None,
        created_at: now,
        updated_at: now,
    };

    let _ = state.engine.upsert_external_record(&initial_rec);
    let _ = app.emit(
        "vayulyn://event",
        DownloadEvent::Added {
            record: Box::new(initial_rec),
        },
    );

    Ok(dl_id)
}

#[tauri::command]
fn get_recent_logs(state: State<'_, AppState>, limit: Option<usize>) -> Vec<LogEntry> {
    state.logger.recent(limit.unwrap_or(250))
}

#[tauri::command]
fn clear_logs(state: State<'_, AppState>) {
    state.logger.clear_memory();
}

#[tauri::command]
fn log_frontend_event(
    state: State<'_, AppState>,
    level: String,
    component: String,
    message: String,
    details: Option<String>,
) {
    let lvl = match level.to_ascii_uppercase().as_str() {
        "ERROR" => LogLevel::Error,
        "WARN" => LogLevel::Warn,
        "DEBUG" => LogLevel::Debug,
        _ => LogLevel::Info,
    };
    state.logger.record(lvl, &component, message, details);
}

#[tauri::command]
fn get_diagnostic_report(state: State<'_, AppState>) -> String {
    let info = build_engine_info(&state);
    let sidecars = detect_sidecars(Some(&state.local_bin_dir));
    let ytdlp_str = if sidecars.ytdlp_available {
        format!(
            "Ready (`{}`)",
            sidecars.ytdlp_path.as_deref().unwrap_or("PATH")
        )
    } else {
        "Not installed".to_string()
    };
    let ffmpeg_str = if sidecars.ffmpeg_available {
        format!(
            "Ready (`{}`)",
            sidecars.ffmpeg_path.as_deref().unwrap_or("PATH")
        )
    } else {
        "Not installed".to_string()
    };
    let settings_summary = format!(
        "max_concurrent={}, default_conns={}, min_split_kib={}, retries={}, timeouts={}s/{}s, proxy={}",
        info.max_concurrent_downloads,
        info.default_max_connections,
        info.min_split_kib,
        info.max_retries_per_segment,
        info.connect_timeout_secs,
        info.read_timeout_secs,
        info.proxy_url.as_deref().unwrap_or("system")
    );
    state.logger.build_report(
        &info.version,
        &info.default_download_dir,
        &ytdlp_str,
        &ffmpeg_str,
        &settings_summary,
    )
}

#[tauri::command]
fn open_log_folder(state: State<'_, AppState>) -> Result<(), String> {
    let dir = state.logger.log_dir().to_string_lossy().into_owned();
    #[cfg(target_os = "windows")]
    {
        Command::new("explorer")
            .arg(&dir)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "linux")]
    {
        Command::new("xdg-open")
            .arg(&dir)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(&dir)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
async fn extract_zip_archive(path: String) -> Result<String, String> {
    let out = extract_zip_safe(PathBuf::from(path))
        .await
        .map_err(|e| e.to_string())?;
    Ok(out.to_string_lossy().into_owned())
}

#[tauri::command]
fn open_file_in_os(path: String) -> Result<(), String> {
    if !Path::new(&path).exists() {
        return Err(format!("File no longer exists on disk: {path}"));
    }
    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("cmd");
        cmd.args(["/C", "start", "", &path]);
        hide_console_window(&mut cmd);
        cmd.spawn().map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "linux")]
    {
        Command::new("xdg-open")
            .arg(&path)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(&path)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn reveal_in_explorer(path: String) -> Result<(), String> {
    if !Path::new(&path).exists() {
        return Err(format!("File no longer exists on disk: {path}"));
    }
    #[cfg(target_os = "windows")]
    {
        Command::new("explorer")
            .args(["/select,", &path])
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "linux")]
    {
        let parent = PathBuf::from(&path)
            .parent()
            .map_or_else(|| path.clone(), |p| p.to_string_lossy().into_owned());
        Command::new("xdg-open")
            .arg(&parent)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .args(["-R", &path])
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn perform_safe_quit(app: AppHandle) {
    let engine = app.state::<AppState>().engine.clone();
    let active_media = Arc::clone(&app.state::<AppState>().active_media);
    let allow_exit = Arc::clone(&app.state::<AppState>().allow_exit);
    let automation = Arc::clone(&app.state::<AppState>().automation);
    let logger = app.state::<AppState>().logger.clone();

    tauri::async_runtime::spawn(async move {
        logger.info("system", "Safe exit requested — checkpointing active downloads...");
        automation
            .shutdown_on_complete
            .store(false, Ordering::Relaxed);
        let _ = cancel_system_shutdown();

        let _ = engine.pause_all().await;
        if let Ok(mut guard) = active_media.lock() {
            for (id, job) in guard.drain() {
                job.cancel.cancel();
                if let Ok(Some(mut rec)) = engine.get_download(&id) {
                    rec.status = DownloadStatus::Paused;
                    rec.error_message = None;
                    rec.updated_at = chrono::Utc::now();
                    let _ = engine.upsert_external_record(&rec);
                }
            }
        }
        allow_exit.store(true, Ordering::SeqCst);
        logger.info("system", "Safe exit complete.");
        app.exit(0);
    });
}

fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "Show Vayulyn", true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let resume_all =
        MenuItem::with_id(app, "resume_all", "Resume All Queued", true, None::<&str>)?;
    let pause_all =
        MenuItem::with_id(app, "pause_all", "Pause All Active", true, None::<&str>)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Vayulyn (Safe Exit)", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &sep1, &resume_all, &pause_all, &sep2, &quit])?;

    let mut builder = TrayIconBuilder::new()
        .menu(&menu)
        .tooltip("Vayulyn Download Manager")
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => {
                if let Some(win) = app.get_webview_window("main") {
                    let _ = win.unminimize();
                    let _ = win.show();
                    let _ = win.set_focus();
                }
            }
            "resume_all" => {
                let app_bg = app.clone();
                tauri::async_runtime::spawn(async move {
                    let state = app_bg.state::<AppState>();
                    let engine = state.engine.clone();
                    let mut started = 0usize;
                    if let Ok(list) = engine.list_downloads() {
                        for rec in list.into_iter().rev() {
                            if !rec.id.starts_with("media-")
                                && matches!(
                                    rec.status,
                                    DownloadStatus::Queued | DownloadStatus::Paused
                                )
                            {
                                if let Ok(mut counts) = state.auto_retry_counts.lock() {
                                    counts.remove(&rec.id);
                                }
                                if engine.start_background(&rec.id).is_ok() {
                                    started += 1;
                                }
                            }
                        }
                    }
                    state.logger.info(
                        "tray",
                        format!("System Tray Resume All queued {started} download(s)"),
                    );
                    let msg = if started > 0 {
                        format!("Resumed {started} queued download(s) from System Tray.")
                    } else {
                        "No queued or paused downloads to resume.".to_string()
                    };
                    let _ = app_bg.emit("vayulyn://toast", msg);
                });
            }
            "pause_all" => {
                let app_bg = app.clone();
                tauri::async_runtime::spawn(async move {
                    let engine = app_bg.state::<AppState>().engine.clone();
                    let active_media = Arc::clone(&app_bg.state::<AppState>().active_media);
                    let core_n = engine.pause_all().await;
                    let mut media_n = 0usize;
                    if let Ok(mut guard) = active_media.lock() {
                        for (id, job) in guard.drain() {
                            job.cancel.cancel();
                            media_n += 1;
                            if let Ok(Some(mut rec)) = engine.get_download(&id) {
                                rec.status = DownloadStatus::Paused;
                                rec.error_message = None;
                                rec.updated_at = chrono::Utc::now();
                                let _ = engine.upsert_external_record(&rec);
                            }
                            let _ = app_bg.emit(
                                "vayulyn://event",
                                DownloadEvent::StateChanged {
                                    download_id: id,
                                    status: DownloadStatus::Paused,
                                    error_message: None,
                                },
                            );
                        }
                    }
                    let total = core_n + media_n;
                    let _ = app_bg.emit(
                        "vayulyn://toast",
                        format!("Paused {total} active download(s) from System Tray."),
                    );
                });
            }
            "quit" => {
                perform_safe_quit(app.clone());
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let app = tray.app_handle();
                if let Some(win) = app.get_webview_window("main") {
                    let _ = win.unminimize();
                    let _ = win.show();
                    let _ = win.set_focus();
                }
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    let _ = builder.build(app)?;
    Ok(())
}

fn load_persisted_settings(path: &std::path::Path) -> PersistedSettings {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_persisted_settings(path: &std::path::Path, settings: &PersistedSettings) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(settings) {
        let _ = std::fs::write(path, json);
    }
}

fn default_paths() -> (EngineConfig, PathBuf, PathBuf, PathBuf, PersistedSettings) {
    let (opt_final, opt_temp) = detect_optimal_default_dirs();
    let data_dir = dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Vayulyn");
    let bin_dir = data_dir.join("bin");
    let settings_path = data_dir.join("settings.json");
    let mut persisted = load_persisted_settings(&settings_path);
    // Safety guard: never carry over armed "Auto-Shutdown PC" across restarts.
    persisted.shutdown_on_complete = false;

    let download_dir = persisted
        .default_download_dir
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map_or(opt_final, PathBuf::from);
    let temp_dir = persisted
        .temp_download_dir
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map_or(opt_temp, PathBuf::from);
    let _ = std::fs::create_dir_all(&download_dir);
    let _ = std::fs::create_dir_all(&temp_dir);

    let cfg = EngineConfig {
        default_download_dir: download_dir,
        temp_download_dir: Some(temp_dir),
        database_path: data_dir.join("vayulyn.db"),
        max_concurrent_downloads: persisted.max_concurrent_downloads.clamp(1, 16),
        default_max_connections: persisted.default_max_connections.clamp(1, 32),
        host_connection_limits: persisted.host_connection_limits.clone(),
        prefer_http1_for_segments: persisted.prefer_http1_for_segments,
        min_split_bytes: persisted.min_split_kib.clamp(64, 16_384) * 1024,
        max_retries_per_segment: persisted.max_retries_per_segment.clamp(0, 30),
        connect_timeout_secs: persisted.connect_timeout_secs.clamp(5, 120),
        read_timeout_secs: persisted.read_timeout_secs.clamp(5, 300),
        global_speed_limit_bps: persisted.global_speed_limit_bps,
        proxy_url: persisted.proxy_url.clone(),
        ..EngineConfig::default()
    };
    (cfg, data_dir, bin_dir, settings_path, persisted)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Single-instance guard: if Vayulyn is already running (e.g. minimized in System Tray),
    // focus the existing window instead of spawning a second instance fighting over SQLite & port 47892.
    if companion::try_focus_existing_instance() {
        return;
    }

    let (cfg, data_dir, local_bin_dir, settings_path, persisted) = default_paths();
    let sessions_path = data_dir.join("sessions.json");
    let default_dir = cfg.default_download_dir.clone();
    let max_media_concurrent = cfg.max_concurrent_downloads.clamp(1, 16);
    let logger = DiagnosticsLogger::new(&data_dir);
    let sidecars_boot = detect_sidecars(Some(&local_bin_dir));
    logger.info(
        "system",
        format!(
            "Vayulyn v{} starting (os={}, yt-dlp={}, ffmpeg={}, max_concurrent={}, default_conns={}, close_to_tray={})",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            sidecars_boot.ytdlp_available,
            sidecars_boot.ffmpeg_available,
            max_media_concurrent,
            persisted.default_max_connections,
            persisted.close_to_tray
        ),
    );
    let engine = DownloadEngine::new(cfg).expect("failed to initialize Vayulyn core engine");
    for sess in companion::load_domain_sessions(&sessions_path) {
        engine.set_domain_session(&sess.host, sess.headers);
    }
    let automation = Arc::new(AutomationFlags {
        auto_sort: AtomicBool::new(persisted.auto_sort),
        auto_extract_zip: AtomicBool::new(persisted.auto_extract_zip),
        shutdown_on_complete: AtomicBool::new(persisted.shutdown_on_complete),
    });
    let settings_arc = Arc::new(std::sync::Mutex::new(persisted));
    let active_media_arc: Arc<std::sync::Mutex<HashMap<String, ActiveMediaJob>>> =
        Arc::new(std::sync::Mutex::new(HashMap::new()));
    let allow_exit = Arc::new(AtomicBool::new(false));
    let auto_retry_counts: Arc<std::sync::Mutex<HashMap<String, u32>>> =
        Arc::new(std::sync::Mutex::new(HashMap::new()));
    let system_health = Arc::new(std::sync::Mutex::new(SystemHealthStatus::default()));

    let event_engine = engine.clone();
    let companion_engine = engine.clone();
    let watchdog_engine = engine.clone();
    let watchdog_settings = Arc::clone(&settings_arc);
    let watchdog_media = Arc::clone(&active_media_arc);
    let watchdog_retries = Arc::clone(&auto_retry_counts);
    let watchdog_health = Arc::clone(&system_health);
    let watchdog_logger = logger.clone();
    let post_automation = Arc::clone(&automation);
    let setup_logger = logger.clone();
    let event_logger = logger.clone();

    let companion_sessions_path = sessions_path.clone();
    tauri::Builder::default()
        .manage(AppState {
            engine,
            local_bin_dir,
            settings_path,
            sessions_path,
            settings_lock: settings_arc,
            automation,
            active_media: active_media_arc,
            media_specs: Arc::new(std::sync::Mutex::new(HashMap::new())),
            media_semaphore: Arc::new(Semaphore::new(max_media_concurrent)),
            media_seq: AtomicU64::new(0),
            allow_exit,
            auto_retry_counts,
            system_health,
            logger,
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle();
                let state = app.state::<AppState>();
                if state.allow_exit.load(Ordering::SeqCst) {
                    return;
                }
                let close_to_tray = state
                    .settings_lock
                    .lock()
                    .map(|g| g.close_to_tray)
                    .unwrap_or(true);
                if close_to_tray {
                    api.prevent_close();
                    let _ = window.hide();
                    state.logger.info(
                        "system",
                        "Window closed -> minimized to System Tray (downloads continue)",
                    );
                    let _ = app.emit(
                        "vayulyn://toast",
                        "Minimized to System Tray — downloads keep running in the background.",
                    );
                } else {
                    let core_active = state.engine.list_downloads().map_or(0, |list| {
                        list.iter()
                            .filter(|d| {
                                !d.id.starts_with("media-")
                                    && matches!(
                                        d.status,
                                        DownloadStatus::Queued
                                            | DownloadStatus::Probing
                                            | DownloadStatus::Downloading
                                            | DownloadStatus::Verifying
                                    )
                            })
                            .count()
                    });
                    let media_active = state.active_media.lock().map_or(0, |g| g.len());
                    let total_active = core_active + media_active;
                    if total_active > 0 {
                        api.prevent_close();
                        let _ = window.emit("vayulyn://close-confirm", total_active);
                    }
                }
            }
        })
        .setup(move |app| {
            setup_logger.attach_app(app.handle().clone());
            let _ = setup_tray(app.handle());
            companion::spawn_companion_bridge(
                companion_engine,
                app.handle().clone(),
                setup_logger.clone(),
                companion_sessions_path,
            );

            // Background Wake-Lock & Network Auto-Reconnect Watchdog.
            let watchdog_app = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let mut wake_guard: Option<WakeLockGuard> = None;
                let mut idle_ticks = 0u32;
                let mut tick = 0u64;
                let mut was_offline = false;
                let mut last_health = SystemHealthStatus::default();

                loop {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    tick += 1;

                    let (prevent_sleep, auto_retry_enabled, max_cycles) = watchdog_settings
                        .lock()
                        .map(|g| {
                            (
                                g.prevent_sleep,
                                g.auto_retry_on_reconnect,
                                g.max_auto_reconnect_cycles,
                            )
                        })
                        .unwrap_or((true, true, 5));

                    let core_active = watchdog_engine.active_count().await;
                    let media_active = watchdog_media.lock().map_or(0, |g| g.len());
                    let active_now = core_active + media_active;

                    if prevent_sleep && active_now > 0 {
                        idle_ticks = 0;
                        if wake_guard.is_none() {
                            wake_guard = WakeLockGuard::acquire();
                            if wake_guard.is_some() {
                                watchdog_logger.info(
                                    "system",
                                    "Wake-Lock engaged (keeping PC awake during active downloads)",
                                );
                            }
                        }
                    } else {
                        idle_ticks += 1;
                        if wake_guard.is_some() && (!prevent_sleep || idle_ticks >= 2) {
                            wake_guard = None;
                            watchdog_logger.info(
                                "system",
                                "Wake-Lock released (all downloads idle/paused)",
                            );
                        }
                    }

                    let mut next_online = last_health.online;
                    let mut pending_retries = 0usize;

                    if auto_retry_enabled && max_cycles > 0 && tick.is_multiple_of(2) {
                        let candidates: Vec<DownloadRecord> = watchdog_engine
                            .list_downloads()
                            .unwrap_or_default()
                            .into_iter()
                            .filter(|rec| {
                                if rec.id.starts_with("media-")
                                    || rec.status != DownloadStatus::Failed
                                {
                                    return false;
                                }
                                let is_transient = rec
                                    .error_message
                                    .as_deref()
                                    .is_some_and(is_transient_error_message);
                                if !is_transient {
                                    return false;
                                }
                                let used = watchdog_retries
                                    .lock()
                                    .ok()
                                    .and_then(|g| g.get(&rec.id).copied())
                                    .unwrap_or(0);
                                used < max_cycles
                            })
                            .collect();

                        if !candidates.is_empty() {
                            pending_retries = candidates.len();
                            let client = watchdog_engine.http_client();
                            let is_online = check_internet_connectivity(&client).await;
                            next_online = is_online;

                            if is_online {
                                if was_offline {
                                    // Flush stale pooled HTTP/2 sockets left over from dead Wi-Fi/VPN interface.
                                    watchdog_engine.reset_connection_pool();
                                    watchdog_logger.info(
                                        "network",
                                        "Network reconnected — flushed stale HTTP connection pool",
                                    );
                                    was_offline = false;
                                }
                                let mut resumed = 0usize;
                                for rec in candidates {
                                    let allowed = watchdog_retries
                                        .lock()
                                        .map(|mut g| {
                                            let c = g.entry(rec.id.clone()).or_insert(0);
                                            if *c < max_cycles {
                                                *c += 1;
                                                true
                                            } else {
                                                false
                                            }
                                        })
                                        .unwrap_or(false);
                                    if allowed && watchdog_engine.start_background(&rec.id).is_ok()
                                    {
                                        resumed += 1;
                                    }
                                }
                                if resumed > 0 {
                                    pending_retries = 0;
                                    watchdog_logger.info(
                                        "network",
                                        format!(
                                            "Connection restored — auto-resumed {resumed} transient failed download(s)"
                                        ),
                                    );
                                    let _ = watchdog_app.emit(
                                        "vayulyn://toast",
                                        format!(
                                            "Connection restored — auto-resuming {resumed} download(s)."
                                        ),
                                    );
                                }
                            } else {
                                was_offline = true;
                            }
                        } else {
                            next_online = true;
                        }
                    }

                    let current = SystemHealthStatus {
                        online: next_online,
                        wake_lock_active: wake_guard.is_some(),
                        pending_auto_retries: pending_retries,
                    };
                    if current != last_health {
                        last_health = current.clone();
                        if let Ok(mut g) = watchdog_health.lock() {
                            *g = current.clone();
                        }
                        let _ = watchdog_app.emit("vayulyn://system-status", &current);
                    }
                }
            });

            let app_handle = app.handle().clone();
            let mut rx = event_engine.subscribe();
            let hook_engine = event_engine.clone();
            tauri::async_runtime::spawn(async move {
                while let Ok(evt) = rx.recv().await {
                    match &evt {
                        DownloadEvent::Added { record } => {
                            event_logger.info(
                                "engine",
                                format!(
                                    "Added download {}: {} ({})",
                                    record.id, record.filename, record.url
                                ),
                            );
                        }
                        DownloadEvent::StateChanged {
                            download_id,
                            status,
                            error_message,
                        } => {
                            if matches!(
                                status,
                                DownloadStatus::Failed | DownloadStatus::LinkExpired
                            ) {
                                event_logger.error(
                                    "engine",
                                    format!("Download {download_id} changed state to {status:?}"),
                                    error_message.clone(),
                                );
                            } else {
                                event_logger.debug(
                                    "engine",
                                    format!("Download {download_id} -> {status:?}"),
                                    error_message.clone(),
                                );
                            }
                        }
                        DownloadEvent::Completed {
                            download_id,
                            final_path,
                            ..
                        } => {
                            event_logger.info(
                                "engine",
                                format!(
                                    "Download {download_id} completed -> {}",
                                    final_path.display()
                                ),
                            );
                        }
                        _ => {}
                    }
                    let _ = app_handle.emit("vayulyn://event", &evt);

                    if let DownloadEvent::Completed { final_path, .. } = evt {
                        let mut active_path = final_path;
                        if post_automation.auto_extract_zip.load(Ordering::Relaxed)
                            && active_path
                                .extension()
                                .and_then(|e| e.to_str())
                                .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
                        {
                            let _ = extract_zip_safe(active_path.clone()).await;
                        }
                        if post_automation.auto_sort.load(Ordering::Relaxed) {
                            if let Ok(moved) = auto_sort_file(&active_path, &default_dir) {
                                active_path = moved;
                            }
                        }
                        let _ = active_path;
                        if post_automation.shutdown_on_complete.load(Ordering::Relaxed) {
                            let has_active = hook_engine.list_downloads().is_ok_and(|list| {
                                list.iter().any(|d| {
                                    matches!(
                                        d.status,
                                        DownloadStatus::Queued
                                            | DownloadStatus::Probing
                                            | DownloadStatus::Downloading
                                            | DownloadStatus::Verifying
                                    )
                                })
                            });
                            if !has_active {
                                let _ = schedule_system_shutdown();
                            }
                        }
                    }
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_engine_info,
            list_downloads,
            get_segments,
            probe_url,
            add_and_start_download,
            expand_batch_urls,
            extract_grabbed_links,
            extract_grabbed_batch,
            verify_batch_urls,
            add_batch_downloads,
            add_batch_downloads_pro,
            download_stream_url,
            pause_download,
            resume_download,
            start_all_queued,
            retry_all_failed,
            pause_all_active,
            check_disk_space,
            check_duplicate_url,
            hide_to_tray,
            safe_quit_app,
            cancel_shutdown_command,
            get_system_health,
            open_url_in_browser,
            list_domain_sessions,
            save_domain_session,
            remove_domain_session,
            browse_folder,
            prestart_intercept_download,
            commit_intercept_download,
            cancel_intercept_download,
            delete_downloads_bulk,
            pause_downloads_bulk,
            resume_downloads_bulk,
            redownload_item,
            refresh_download_link,
            delete_download,
            set_global_speed_limit,
            set_max_concurrent_downloads,
            set_automation_flags,
            update_engine_settings,
            reset_optimal_settings,
            get_sidecar_status,
            install_ytdlp_sidecar,
            install_ffmpeg_sidecar,
            probe_media_ytdlp,
            download_media_ytdlp,
            get_recent_logs,
            clear_logs,
            log_frontend_event,
            get_diagnostic_report,
            open_log_folder,
            extract_zip_archive,
            open_file_in_os,
            reveal_in_explorer,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Vayulyn desktop application");
}
