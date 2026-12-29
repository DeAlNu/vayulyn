//! Tauri v2 backend adapter bridging the React UI to `vayulyn-core`.

#![forbid(unsafe_code)]

mod companion;
mod diagnostics;

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use diagnostics::{DiagnosticsLogger, LogEntry, LogLevel};
use serde::{Deserialize, Serialize};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::Semaphore;
use vayulyn_core::{
    batch::{
        extract_and_expand_urls, extract_grabbed_batch as core_extract_grabbed_batch,
        extract_grabbed_links as core_extract_grabbed_links,
        verify_batch_urls as core_verify_batch_urls, GrabbedBatch, GrabbedLink, VerifiedLink,
    },
    dash::download_dash_stream,
    hls::download_hls_stream,
    hooks::{
        auto_sort_file, cancel_system_shutdown, detect_sidecars, download_ytdlp_media_streaming,
        extract_ffmpeg_binaries_from_zip, extract_zip_safe, hide_console_window, probe_ytdlp_media,
        remux_ts_to_mp4_if_available, schedule_system_shutdown, MediaCancelHandle,
        MediaExtractInfo, SidecarStatus,
    },
    sanitizer::sanitize_filename,
    DownloadEngine, DownloadEvent, DownloadProgress, DownloadRecord, DownloadRequest,
    DownloadStatus, DuplicatePolicy, EngineConfig, ExpectedChecksum, ProbeMetadata, Segment,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedSettings {
    #[serde(default)]
    global_speed_limit_bps: Option<u64>,
    #[serde(default = "default_max_concurrent")]
    max_concurrent_downloads: usize,
    #[serde(default = "default_max_conns")]
    default_max_connections: usize,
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
}

impl Default for PersistedSettings {
    fn default() -> Self {
        Self {
            global_speed_limit_bps: None,
            max_concurrent_downloads: default_max_concurrent(),
            default_max_connections: default_max_conns(),
            min_split_kib: default_min_split_kib(),
            max_retries_per_segment: default_max_retries(),
            connect_timeout_secs: default_connect_timeout(),
            read_timeout_secs: default_read_timeout(),
            auto_sort: false,
            auto_extract_zip: false,
            shutdown_on_complete: false,
            proxy_url: None,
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
    settings_lock: std::sync::Mutex<PersistedSettings>,
    automation: Arc<AutomationFlags>,
    active_media: Arc<std::sync::Mutex<HashMap<String, ActiveMediaJob>>>,
    media_specs: Arc<std::sync::Mutex<HashMap<String, MediaJobSpec>>>,
    media_semaphore: Arc<Semaphore>,
    media_seq: AtomicU64,
    logger: DiagnosticsLogger,
}

#[derive(Debug, Serialize)]
struct EngineInfo {
    version: String,
    default_download_dir: String,
    database_path: String,
    log_file_path: String,
    global_speed_limit_bps: Option<u64>,
    max_concurrent_downloads: usize,
    default_max_connections: usize,
    min_split_kib: u64,
    max_retries_per_segment: u32,
    connect_timeout_secs: u64,
    read_timeout_secs: u64,
    auto_sort: bool,
    auto_extract_zip: bool,
    shutdown_on_complete: bool,
    proxy_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct EngineSettingsPayload {
    global_speed_limit_bps: Option<u64>,
    max_concurrent_downloads: usize,
    default_max_connections: usize,
    min_split_kib: u64,
    max_retries_per_segment: u32,
    connect_timeout_secs: u64,
    read_timeout_secs: u64,
    auto_sort: bool,
    auto_extract_zip: bool,
    shutdown_on_complete: bool,
    proxy_url: Option<String>,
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
        database_path: cfg.database_path.to_string_lossy().into_owned(),
        log_file_path: state.logger.log_file().to_string_lossy().into_owned(),
        global_speed_limit_bps: persisted.global_speed_limit_bps,
        max_concurrent_downloads: persisted.max_concurrent_downloads,
        default_max_connections: persisted.default_max_connections,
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

const fn default_true() -> bool {
    true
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
    let results =
        core_verify_batch_urls(state.engine.http_client(), &urls, &hdrs, 6, resolve).await;
    let online = results.iter().filter(|r| r.online).count();
    let resolved = results.iter().filter(|r| r.was_resolved).count();
    state.logger.info(
        "batch",
        format!(
            "Batch verification done: {online}/{} online ({resolved} hoster pages resolved)",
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
    for item in payload.items {
        let req = DownloadRequest {
            url: item.url,
            save_dir: Some(target_dir.clone()),
            filename: item.filename.filter(|s| !s.trim().is_empty()),
            referrer_page_url: item.referrer_page_url,
            headers: BTreeMap::new(),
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
            if payload.start_immediately && rec.status != DownloadStatus::Completed {
                let _ = state.engine.start_background(&rec.id);
            }
            added.push(rec);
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
fn resume_download(
    app: AppHandle,
    state: State<'_, AppState>,
    download_id: String,
) -> Result<(), String> {
    if download_id.starts_with("media-") {
        let spec = state
            .media_specs
            .lock()
            .ok()
            .and_then(|g| g.get(&download_id).cloned())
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
fn start_all_queued(state: State<'_, AppState>) -> Result<usize, String> {
    let list = state.engine.list_downloads().map_err(|e| e.to_string())?;
    let mut started = 0usize;
    for rec in list {
        if matches!(rec.status, DownloadStatus::Queued | DownloadStatus::Paused)
            && state.engine.start_background(&rec.id).is_ok()
        {
            started += 1;
        }
    }
    Ok(started)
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
    if download_id.starts_with("media-") {
        if let Ok(mut guard) = state.active_media.lock() {
            if let Some(job) = guard.remove(&download_id) {
                job.cancel.cancel();
            }
        }
        if let Ok(mut specs) = state.media_specs.lock() {
            specs.remove(&download_id);
        }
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
) -> EngineInfo {
    let clean = PersistedSettings {
        global_speed_limit_bps: payload.global_speed_limit_bps.filter(|&v| v > 0),
        max_concurrent_downloads: payload.max_concurrent_downloads.clamp(1, 16),
        default_max_connections: payload.default_max_connections.clamp(1, 32),
        min_split_kib: payload.min_split_kib.clamp(64, 16_384),
        max_retries_per_segment: payload.max_retries_per_segment.clamp(0, 30),
        connect_timeout_secs: payload.connect_timeout_secs.clamp(5, 120),
        read_timeout_secs: payload.read_timeout_secs.clamp(5, 300),
        auto_sort: payload.auto_sort,
        auto_extract_zip: payload.auto_extract_zip,
        shutdown_on_complete: payload.shutdown_on_complete,
        proxy_url: payload.proxy_url.filter(|s| !s.trim().is_empty()),
    };

    state
        .engine
        .set_global_speed_limit(clean.global_speed_limit_bps);
    state
        .engine
        .set_max_concurrent_downloads(clean.max_concurrent_downloads);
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
    build_engine_info(&state)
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
    state
        .engine
        .set_global_speed_limit(optimal.global_speed_limit_bps);
    state
        .engine
        .set_max_concurrent_downloads(optimal.max_concurrent_downloads);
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
                        avg_speed_bps,
                        peak_speed_bps: peak_bps,
                        elapsed_secs: started.elapsed().as_secs(),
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

fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "Show Vayulyn", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Vayulyn", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &quit])?;

    let mut builder = TrayIconBuilder::new()
        .menu(&menu)
        .tooltip("Vayulyn Download Manager")
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => {
                if let Some(win) = app.get_webview_window("main") {
                    let _ = win.show();
                    let _ = win.set_focus();
                }
            }
            "quit" => {
                app.exit(0);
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
    let download_dir = dirs::download_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Vayulyn");
    let data_dir = dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Vayulyn");
    let bin_dir = data_dir.join("bin");
    let settings_path = data_dir.join("settings.json");
    let persisted = load_persisted_settings(&settings_path);

    let cfg = EngineConfig {
        default_download_dir: download_dir,
        database_path: data_dir.join("vayulyn.db"),
        max_concurrent_downloads: persisted.max_concurrent_downloads.clamp(1, 16),
        default_max_connections: persisted.default_max_connections.clamp(1, 32),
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
    let (cfg, data_dir, local_bin_dir, settings_path, persisted) = default_paths();
    let default_dir = cfg.default_download_dir.clone();
    let max_media_concurrent = cfg.max_concurrent_downloads.clamp(1, 16);
    let logger = DiagnosticsLogger::new(&data_dir);
    let sidecars_boot = detect_sidecars(Some(&local_bin_dir));
    logger.info(
        "system",
        format!(
            "Vayulyn v{} starting (os={}, yt-dlp={}, ffmpeg={}, max_concurrent={}, default_conns={})",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            sidecars_boot.ytdlp_available,
            sidecars_boot.ffmpeg_available,
            max_media_concurrent,
            persisted.default_max_connections
        ),
    );
    let engine = DownloadEngine::new(cfg).expect("failed to initialize Vayulyn core engine");
    let automation = Arc::new(AutomationFlags {
        auto_sort: AtomicBool::new(persisted.auto_sort),
        auto_extract_zip: AtomicBool::new(persisted.auto_extract_zip),
        shutdown_on_complete: AtomicBool::new(persisted.shutdown_on_complete),
    });

    let event_engine = engine.clone();
    let companion_engine = engine.clone();
    let post_automation = Arc::clone(&automation);
    let setup_logger = logger.clone();
    let event_logger = logger.clone();

    tauri::Builder::default()
        .manage(AppState {
            engine,
            local_bin_dir,
            settings_path,
            settings_lock: std::sync::Mutex::new(persisted),
            automation,
            active_media: Arc::new(std::sync::Mutex::new(HashMap::new())),
            media_specs: Arc::new(std::sync::Mutex::new(HashMap::new())),
            media_semaphore: Arc::new(Semaphore::new(max_media_concurrent)),
            media_seq: AtomicU64::new(0),
            logger,
        })
        .setup(move |app| {
            setup_logger.attach_app(app.handle().clone());
            let _ = setup_tray(app.handle());
            companion::spawn_companion_bridge(
                companion_engine,
                app.handle().clone(),
                setup_logger.clone(),
            );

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
