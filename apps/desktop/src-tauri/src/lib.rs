//! Tauri v2 backend adapter bridging the React UI to `vayulyn-core`.

#![forbid(unsafe_code)]

mod companion;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;

use serde::{Deserialize, Serialize};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State};
use vayulyn_core::{
    hooks::{detect_sidecars, SidecarStatus},
    DownloadEngine, DownloadRecord, DownloadRequest, EngineConfig, ExpectedChecksum, ProbeMetadata,
    Segment,
};

struct AppState {
    engine: DownloadEngine,
}

#[derive(Debug, Serialize)]
struct EngineInfo {
    version: String,
    default_download_dir: String,
    database_path: String,
    global_speed_limit_bps: Option<u64>,
    default_max_connections: usize,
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
    EngineInfo {
        version: env!("CARGO_PKG_VERSION").to_string(),
        default_download_dir: cfg.default_download_dir.to_string_lossy().into_owned(),
        database_path: cfg.database_path.to_string_lossy().into_owned(),
        global_speed_limit_bps: cfg.global_speed_limit_bps,
        default_max_connections: cfg.default_max_connections,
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
fn get_sidecar_status() -> SidecarStatus {
    detect_sidecars()
}

#[tauri::command]
fn set_global_speed_limit(state: State<'_, AppState>, limit_bps: Option<u64>) {
    state.engine.set_global_speed_limit(limit_bps);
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

fn default_engine_config() -> EngineConfig {
    let download_dir = dirs::download_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Vayulyn");
    let data_dir = dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Vayulyn");

    EngineConfig {
        default_download_dir: download_dir,
        database_path: data_dir.join("vayulyn.db"),
        ..EngineConfig::default()
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let engine = DownloadEngine::new(default_engine_config())
        .expect("failed to initialize Vayulyn core download engine");
    let event_engine = engine.clone();
    let companion_engine = engine.clone();

    tauri::Builder::default()
        .manage(AppState { engine })
        .setup(move |app| {
            let _ = setup_tray(app.handle());
            companion::spawn_companion_bridge(companion_engine);
            let app_handle = app.handle().clone();
            let mut rx = event_engine.subscribe();
            tauri::async_runtime::spawn(async move {
                while let Ok(evt) = rx.recv().await {
                    let _ = app_handle.emit("vayulyn://event", &evt);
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
            pause_download,
            resume_download,
            refresh_download_link,
            delete_download,
            set_global_speed_limit,
            get_sidecar_status,
            open_file_in_os,
            reveal_in_explorer,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Vayulyn desktop application");
}
