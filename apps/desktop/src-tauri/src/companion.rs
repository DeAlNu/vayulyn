//! Loopback-only (`127.0.0.1:47892`) companion HTTP bridge for the Vayulyn
//! Manifest V3 browser extension and `vayulyn-native-host`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use vayulyn_core::{DomainSession, DownloadEngine, DownloadRequest};

use crate::diagnostics::DiagnosticsLogger;

pub const COMPANION_PORT: u16 = 47_892;
const MAX_HTTP_BODY_BYTES: usize = 2 * 1024 * 1024;
static INTERCEPT_SEQ: AtomicU64 = AtomicU64::new(1);

/// Attempts to focus an already-running Vayulyn instance via the loopback bridge.
/// Returns `true` if another instance responded `200 OK` (so this process should exit).
pub fn try_focus_existing_instance() -> bool {
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpStream};
    use std::time::Duration;

    let addr: SocketAddr = ([127, 0, 0, 1], COMPANION_PORT).into();
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(250)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(400)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(400)));
    let req = format!(
        "POST /api/v1/focus HTTP/1.1\r\nHost: 127.0.0.1:{COMPANION_PORT}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    if stream.write_all(req.as_bytes()).is_err() {
        return false;
    }
    let mut buf = [0u8; 128];
    let Ok(n) = stream.read(&mut buf) else {
        return false;
    };
    String::from_utf8_lossy(&buf[..n]).contains(" 200 ")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InterceptPayload {
    #[serde(default)]
    pub intercept_id: Option<String>,
    pub url: String,
    pub filename: Option<String>,
    pub referrer_page_url: Option<String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub silent: bool,
}

#[derive(Debug, Deserialize)]
struct BatchPayload {
    raw_text: String,
}

#[derive(Debug, Deserialize)]
struct SessionSyncPayload {
    host: String,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(default)]
    cookie_count: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
struct SessionSyncedEvent {
    host: String,
    cookie_count: usize,
}

pub fn save_domain_sessions(path: &Path, sessions: &[DomainSession]) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(sessions) {
        let _ = std::fs::write(path, json);
    }
}

pub fn load_domain_sessions(path: &Path) -> Vec<DomainSession> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn bring_window_to_front(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        // Brief always-on-top pulse reliably brings the confirmation dialog above Chrome/Edge on Windows.
        let _ = win.set_always_on_top(true);
        let _ = win.set_focus();
        let _ = win.set_always_on_top(false);
    }
}

/// Reads a complete HTTP/1.1 request (headers + full `Content-Length` body), preventing
/// truncation when large browser Cookie headers span multiple TCP packets.
async fn read_full_http_request(socket: &mut TcpStream) -> Option<(String, String, String)> {
    let mut buf = Vec::with_capacity(8192);
    let mut chunk = [0u8; 4096];
    let mut header_end = None;
    let mut content_length = 0usize;

    loop {
        let Ok(n) = socket.read(&mut chunk).await else {
            return None;
        };
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > MAX_HTTP_BODY_BYTES + 64 * 1024 {
            return None;
        }

        if header_end.is_none() {
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = Some(pos + 4);
                let hdr_text = String::from_utf8_lossy(&buf[..pos]);
                for line in hdr_text.lines().skip(1) {
                    if let Some((k, v)) = line.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("content-length") {
                            content_length = v.trim().parse::<usize>().unwrap_or(0);
                        }
                    }
                }
            }
        }

        if let Some(end) = header_end {
            if buf.len() >= end + content_length {
                break;
            }
        }
    }

    let end = header_end?;
    let hdr_text = String::from_utf8_lossy(&buf[..end]);
    let first_line = hdr_text.lines().next()?;
    let mut parts = first_line.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();
    let body_end = (end + content_length).min(buf.len());
    let body = String::from_utf8_lossy(&buf[end..body_end]).into_owned();
    Some((method, path, body))
}

/// Spawns the loopback-only companion bridge on `127.0.0.1:47892`.
pub fn spawn_companion_bridge(
    engine: DownloadEngine,
    app_handle: AppHandle,
    logger: DiagnosticsLogger,
    sessions_path: PathBuf,
) {
    tauri::async_runtime::spawn(async move {
        let Ok(listener) = TcpListener::bind(("127.0.0.1", COMPANION_PORT)).await else {
            logger.warn(
                "companion",
                format!("Failed to bind loopback companion bridge on 127.0.0.1:{COMPANION_PORT}"),
                None,
            );
            return;
        };
        logger.info(
            "companion",
            format!("Companion HTTP bridge listening on 127.0.0.1:{COMPANION_PORT}"),
        );

        while let Ok((mut socket, _)) = listener.accept().await {
            let eng = engine.clone();
            let app = app_handle.clone();
            let log = logger.clone();
            let sess_path = sessions_path.clone();
            tauri::async_runtime::spawn(async move {
                let Some((method, path, body_str)) = read_full_http_request(&mut socket).await
                else {
                    return;
                };

                if method == "OPTIONS" {
                    let resp = "HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = socket.write_all(resp.as_bytes()).await;
                    return;
                }

                if method == "GET" && path == "/api/v1/health" {
                    let body = serde_json::json!({
                        "ok": true,
                        "app": "vayulyn",
                        "version": env!("CARGO_PKG_VERSION"),
                    })
                    .to_string();
                    write_json(&mut socket, 200, &body).await;
                    return;
                }

                if method == "POST" && path == "/api/v1/focus" {
                    bring_window_to_front(&app);
                    write_json(&mut socket, 200, r#"{"ok":true,"focused":true}"#).await;
                    return;
                }

                if method == "POST" && path == "/api/v1/resume-all" {
                    let mut resumed = 0usize;
                    if let Ok(list) = eng.list_downloads() {
                        for rec in list.into_iter().rev() {
                            if !rec.id.starts_with("media-")
                                && matches!(
                                    rec.status,
                                    vayulyn_core::DownloadStatus::Queued
                                        | vayulyn_core::DownloadStatus::Paused
                                )
                                && eng.start_background(&rec.id).is_ok()
                            {
                                resumed += 1;
                            }
                        }
                    }
                    log.info(
                        "companion",
                        format!("Companion API resumed {resumed} queued/paused download(s)"),
                    );
                    if resumed > 0 {
                        let _ = app.emit(
                            "vayulyn://toast",
                            format!("Resumed {resumed} download(s)."),
                        );
                    }
                    let out = serde_json::json!({
                        "ok": true,
                        "resumed": resumed,
                    })
                    .to_string();
                    write_json(&mut socket, 200, &out).await;
                    return;
                }

                if method == "POST" && path == "/api/v1/session" {
                    match serde_json::from_str::<SessionSyncPayload>(body_str.trim()) {
                        Ok(payload) => {
                            let host = payload.host.trim().to_ascii_lowercase();
                            let cookie_count = payload.cookie_count.unwrap_or_else(|| {
                                payload
                                    .headers
                                    .get("Cookie")
                                    .map_or(0, |c| c.split(';').filter(|p| !p.trim().is_empty()).count())
                            });
                            eng.set_domain_session(&host, payload.headers);
                            let saved = eng.list_domain_sessions();
                            save_domain_sessions(&sess_path, &saved);
                            log.info(
                                "session",
                                format!(
                                    "Synced browser session for {host} ({cookie_count} cookie(s))"
                                ),
                            );
                            let _ = app.emit(
                                "vayulyn://session-synced",
                                SessionSyncedEvent {
                                    host: host.clone(),
                                    cookie_count,
                                },
                            );
                            let _ = app.emit(
                                "vayulyn://toast",
                                format!(
                                    "Synced browser session for {host} ({cookie_count} cookies) — ready to verify & download."
                                ),
                            );
                            write_json(&mut socket, 200, r#"{"ok":true}"#).await;
                        }
                        Err(err) => {
                            let out = serde_json::json!({
                                "ok": false,
                                "error": format!("invalid session payload: {err}"),
                            })
                            .to_string();
                            write_json(&mut socket, 400, &out).await;
                        }
                    }
                    return;
                }

                if method == "POST" && path == "/api/v1/media" {
                    match serde_json::from_str::<InterceptPayload>(body_str.trim()) {
                        Ok(payload) => {
                            log.info(
                                "companion",
                                format!("Received browser media grab: {}", payload.url),
                            );
                            bring_window_to_front(&app);
                            let _ = app.emit("vayulyn://media-grab", &payload.url);
                            write_json(
                                &mut socket,
                                200,
                                r#"{"ok":true,"message":"opened in Vayulyn video grabber"}"#,
                            )
                            .await;
                        }
                        Err(err) => {
                            let out = serde_json::json!({
                                "ok": false,
                                "error": format!("invalid JSON payload: {err}"),
                            })
                            .to_string();
                            write_json(&mut socket, 400, &out).await;
                        }
                    }
                    return;
                }

                if method == "POST" && path == "/api/v1/batch" {
                    match serde_json::from_str::<BatchPayload>(body_str.trim()) {
                        Ok(payload) => {
                            log.info(
                                "companion",
                                format!(
                                    "Received browser batch grab ({} bytes)",
                                    payload.raw_text.len()
                                ),
                            );
                            bring_window_to_front(&app);
                            let _ = app.emit("vayulyn://batch-grab", &payload.raw_text);
                            write_json(
                                &mut socket,
                                200,
                                r#"{"ok":true,"message":"opened in Vayulyn batch link grabber"}"#,
                            )
                            .await;
                        }
                        Err(err) => {
                            let out = serde_json::json!({
                                "ok": false,
                                "error": format!("invalid JSON payload: {err}"),
                            })
                            .to_string();
                            write_json(&mut socket, 400, &out).await;
                        }
                    }
                    return;
                }

                if method == "POST" && (path == "/api/v1/intercept" || path == "/api/v1/enqueue") {
                    match serde_json::from_str::<InterceptPayload>(body_str.trim()) {
                        Ok(payload) => {
                            log.info(
                                "companion",
                                format!(
                                    "Intercepted browser download (silent={}): {}",
                                    payload.silent, payload.url
                                ),
                            );
                            // Default IDM-style behavior: surface Vayulyn confirmation dialog with
                            // URL, filename, cookies, and auto-probe unless Silent Mode is enabled.
                            if !payload.silent && path == "/api/v1/intercept" {
                                let seq = INTERCEPT_SEQ.fetch_add(1, Ordering::Relaxed);
                                let ms = std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map_or(0, |d| d.as_millis());
                                let mut enriched = payload;
                                enriched.intercept_id = Some(format!("int-{ms}-{seq}"));
                                bring_window_to_front(&app);
                                let _ = app.emit("vayulyn://intercept-download", &enriched);
                                write_json(
                                    &mut socket,
                                    200,
                                    r#"{"ok":true,"mode":"confirm","message":"confirmation dialog opened"}"#,
                                )
                                .await;
                                return;
                            }

                            // Silent mode (AB Download Manager-style): queue & start immediately.
                            let req = DownloadRequest {
                                url: payload.url.clone(),
                                save_dir: None,
                                filename: payload.filename.clone(),
                                referrer_page_url: payload.referrer_page_url.clone(),
                                headers: payload.headers.clone(),
                                max_connections: None,
                                speed_limit_bps: None,
                                expected_checksum: None,
                            };
                            match eng.add_download(req).await {
                                Ok(rec) => {
                                    let _ = eng.start_background(&rec.id);
                                    let _ = app.emit(
                                        "vayulyn://toast",
                                        format!("Started download: {}", rec.filename),
                                    );
                                    let out = serde_json::json!({
                                        "ok": true,
                                        "download_id": rec.id,
                                        "filename": rec.filename,
                                    })
                                    .to_string();
                                    write_json(&mut socket, 200, &out).await;
                                }
                                Err(err) => {
                                    // If silent probe fails, fall back gracefully to the confirmation modal!
                                    bring_window_to_front(&app);
                                    let _ = app.emit("vayulyn://intercept-download", &payload);
                                    let _ = app.emit(
                                        "vayulyn://toast",
                                        format!("Review link in dialog ({err})"),
                                    );
                                    let out = serde_json::json!({
                                        "ok": true,
                                        "mode":"fallback_confirm",
                                        "warning": err.to_string(),
                                    })
                                    .to_string();
                                    write_json(&mut socket, 200, &out).await;
                                }
                            }
                        }
                        Err(err) => {
                            let out = serde_json::json!({
                                "ok": false,
                                "error": format!("invalid JSON payload: {err}"),
                            })
                            .to_string();
                            write_json(&mut socket, 400, &out).await;
                        }
                    }
                    return;
                }

                write_json(&mut socket, 404, r#"{"ok":false,"error":"not found"}"#).await;
            });
        }
    });
}

async fn write_json(socket: &mut TcpStream, status: u16, body: &str) {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        _ => "Not Found",
    };
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = socket.write_all(resp.as_bytes()).await;
}
