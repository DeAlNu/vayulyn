//! Tauri v2 backend adapter bridging the React UI to `vayulyn-core`.

#![forbid(unsafe_code)]

mod companion;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State};
use vayulyn_core::{
    batch::extract_and_expand_urls,
    dash::download_dash_stream,
    hls::download_hls_stream,
    hooks::{
        auto_sort_file, cancel_system_shutdown, detect_sidecars, download_ytdlp_media_streaming,
        extract_zip_safe, probe_ytdlp_media, remux_ts_to_mp4_if_available,
        schedule_system_shutdown, MediaExtractInfo, SidecarStatus,
    },
    sanitizer::sanitize_filename,
    DownloadEngine, DownloadEvent, DownloadProgress, DownloadRecord, DownloadRequest,
    DownloadStatus, EngineConfig, ExpectedChecksum, ProbeMetadata, Segment,
};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct PersistedSettings {
    global_speed_limit_bps: Option<u64>,
    auto_sort: bool,
    auto_extract_zip: bool,
    shutdown_on_complete: bool,
    proxy_url: Option<String>,
}

struct AutomationFlags {
    auto_sort: AtomicBool,
    auto_extract_zip: AtomicBool,
    shutdown_on_complete: AtomicBool,
}

struct AppState {
    engine: DownloadEngine,
    local_bin_dir: PathBuf,
    settings_path: PathBuf,
    settings_lock: std::sync::Mutex<PersistedSettings>,
    automation: Arc<AutomationFlags>,
}

#[derive(Debug, Serialize)]
struct EngineInfo {
    version: String,
    default_download_dir: String,
    database_path: String,
    global_speed_limit_bps: Option<u64>,
    default_max_connections: usize,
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

#[tauri::command]
fn get_engine_info(state: State<'_, AppState>) -> EngineInfo {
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
        global_speed_limit_bps: persisted.global_speed_limit_bps,
        default_max_connections: cfg.default_max_connections,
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
    let req = DownloadRequest {
        url: payload.url,
        save_dir: payload.save_dir.map(PathBuf::from),
        filename: payload.filename,
        referrer_page_url: payload.referrer_page_url,
        headers: payload.headers,
        max_connections: payload.max_connections,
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
fn expand_batch_urls(raw_text: String) -> Vec<String> {
    extract_and_expand_urls(&raw_text)
}

#[tauri::command]
async fn add_batch_downloads(
    state: State<'_, AppState>,
    urls: Vec<String>,
    save_dir: Option<String>,
    max_connections: Option<usize>,
    start_immediately: bool,
) -> Result<Vec<DownloadRecord>, String> {
    let mut added = Vec::new();
    for url in urls {
        let req = DownloadRequest {
            url,
            save_dir: save_dir.as_ref().map(PathBuf::from),
            filename: None,
            referrer_page_url: None,
            headers: BTreeMap::new(),
            max_connections,
            speed_limit_bps: None,
            expected_checksum: None,
        };
        if let Ok(rec) = state.engine.add_download(req).await {
            if start_immediately {
                let _ = state.engine.start_background(&rec.id);
            }
            added.push(rec);
        }
    }
    Ok(added)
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
async fn pause_download(state: State<'_, AppState>, download_id: String) -> Result<(), String> {
    state
        .engine
        .pause(&download_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn resume_download(state: State<'_, AppState>, download_id: String) -> Result<(), String> {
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
    state: State<'_, AppState>,
    download_id: String,
    delete_files: bool,
) -> Result<(), String> {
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

    let target_bin = state.local_bin_dir.join(fname);
    if target_bin.exists() {
        let _ = std::fs::remove_file(&target_bin);
    }

    let mut req = DownloadRequest::new(url);
    req.save_dir = Some(state.local_bin_dir.clone());
    req.filename = Some(fname.to_string());
    let _ = state
        .engine
        .download_now(req)
        .await
        .map_err(|e| e.to_string())?;

    Ok(detect_sidecars(Some(&state.local_bin_dir)))
}

#[tauri::command]
async fn probe_media_ytdlp(
    state: State<'_, AppState>,
    url: String,
) -> Result<MediaExtractInfo, String> {
    probe_ytdlp_media(url, Some(state.local_bin_dir.clone()))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn download_media_ytdlp(
    app: AppHandle,
    state: State<'_, AppState>,
    url: String,
    title: Option<String>,
    format_spec: Option<String>,
    audio_only: bool,
    save_dir: Option<String>,
) -> Result<String, String> {
    let dir = save_dir
        .map(PathBuf::from)
        .unwrap_or_else(|| state.engine.config().default_download_dir.clone());
    let local_bin = state.local_bin_dir.clone();

    let dl_id = format!(
        "media-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis())
    );
    let display_ext = if audio_only { "mp3" } else { "mp4" };
    let safe_title = sanitize_filename(
        &title
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("video.{display_ext}")),
    );
    let now = chrono::Utc::now();
    let initial_path = dir.join(&safe_title);

    let initial_rec = DownloadRecord {
        id: dl_id.clone(),
        url: url.clone(),
        final_url: url.clone(),
        referrer_page_url: Some(url.clone()),
        save_dir: dir.clone(),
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
        status: DownloadStatus::Downloading,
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

    let emit_id = dl_id.clone();
    tauri::async_runtime::spawn(async move {
        let app_prog = app.clone();
        let prog_id = emit_id.clone();
        let result = download_ytdlp_media_streaming(
            url,
            format_spec,
            audio_only,
            dir,
            Some(local_bin),
            move |p| {
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    clippy::cast_precision_loss
                )]
                let downloaded = p
                    .total_bytes
                    .map_or(0, |t| ((t as f64) * (p.percent / 100.0)) as u64);
                let _ = app_prog.emit(
                    "vayulyn://event",
                    DownloadEvent::Progress(DownloadProgress {
                        download_id: prog_id.clone(),
                        downloaded_bytes: downloaded,
                        total_size: p.total_bytes,
                        speed_bps: p.speed_bps,
                        eta_secs: p.eta_secs,
                        active_connections: 1,
                        segments: Vec::new(),
                    }),
                );
            },
        )
        .await;

        match result {
            Ok(final_path) => {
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

    Ok(dl_id)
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
        Command::new("cmd")
            .args(["/C", "start", "", &path])
            .spawn()
            .map_err(|e| e.to_string())?;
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

fn default_paths() -> (EngineConfig, PathBuf, PathBuf, PersistedSettings) {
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
        global_speed_limit_bps: persisted.global_speed_limit_bps,
        proxy_url: persisted.proxy_url.clone(),
        ..EngineConfig::default()
    };
    (cfg, bin_dir, settings_path, persisted)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let (cfg, local_bin_dir, settings_path, persisted) = default_paths();
    let default_dir = cfg.default_download_dir.clone();
    let engine = DownloadEngine::new(cfg).expect("failed to initialize Vayulyn core engine");
    let automation = Arc::new(AutomationFlags {
        auto_sort: AtomicBool::new(persisted.auto_sort),
        auto_extract_zip: AtomicBool::new(persisted.auto_extract_zip),
        shutdown_on_complete: AtomicBool::new(persisted.shutdown_on_complete),
    });

    let event_engine = engine.clone();
    let companion_engine = engine.clone();
    let post_automation = Arc::clone(&automation);

    tauri::Builder::default()
        .manage(AppState {
            engine,
            local_bin_dir,
            settings_path,
            settings_lock: std::sync::Mutex::new(persisted),
            automation,
        })
        .setup(move |app| {
            let _ = setup_tray(app.handle());
            companion::spawn_companion_bridge(companion_engine, app.handle().clone());

            let app_handle = app.handle().clone();
            let mut rx = event_engine.subscribe();
            let hook_engine = event_engine.clone();
            tauri::async_runtime::spawn(async move {
                while let Ok(evt) = rx.recv().await {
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
            add_batch_downloads,
            download_stream_url,
            pause_download,
            resume_download,
            start_all_queued,
            refresh_download_link,
            delete_download,
            set_global_speed_limit,
            set_automation_flags,
            get_sidecar_status,
            install_ytdlp_sidecar,
            probe_media_ytdlp,
            download_media_ytdlp,
            extract_zip_archive,
            open_file_in_os,
            reveal_in_explorer,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Vayulyn desktop application");
}
