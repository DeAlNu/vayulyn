//! Loopback-only (`127.0.0.1:47892`) companion HTTP bridge for the Vayulyn
//! Manifest V3 browser extension and `vayulyn-native-host`.

use std::collections::BTreeMap;

use serde::Deserialize;
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use vayulyn_core::{DownloadEngine, DownloadRequest};

pub const COMPANION_PORT: u16 = 47_892;

#[derive(Debug, Deserialize)]
struct EnqueuePayload {
    url: String,
    filename: Option<String>,
    referrer_page_url: Option<String>,
    #[serde(default)]
    headers: BTreeMap<String, String>,
}

/// Spawns the loopback-only companion bridge on `127.0.0.1:47892`.
pub fn spawn_companion_bridge(engine: DownloadEngine, app_handle: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let Ok(listener) = TcpListener::bind(("127.0.0.1", COMPANION_PORT)).await else {
            return;
        };

        while let Ok((mut socket, _)) = listener.accept().await {
            let eng = engine.clone();
            let app = app_handle.clone();
            tauri::async_runtime::spawn(async move {
                let mut buf = vec![0u8; 64 * 1024];
                let Ok(n) = socket.read(&mut buf).await else {
                    return;
                };
                if n == 0 {
                    return;
                }
                let raw = String::from_utf8_lossy(&buf[..n]);
                let first_line = raw.lines().next().unwrap_or("");
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("");
                let path = parts.next().unwrap_or("");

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

                if method == "POST" && path == "/api/v1/media" {
                    let body_str = raw.split_once("\r\n\r\n").map_or("", |(_, b)| b.trim());
                    match serde_json::from_str::<EnqueuePayload>(body_str) {
                        Ok(payload) => {
                            let _ = app.emit("vayulyn://media-grab", &payload.url);
                            if let Some(win) = app.get_webview_window("main") {
                                let _ = win.show();
                                let _ = win.set_focus();
                            }
                            write_json(
                                &mut socket,
                                200,
                                r#"{"ok":true,"message":"opened in Vayulyn media grabber"}"#,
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

                if method == "POST" && path == "/api/v1/enqueue" {
                    let body_str = raw.split_once("\r\n\r\n").map_or("", |(_, b)| b.trim());
                    match serde_json::from_str::<EnqueuePayload>(body_str) {
                        Ok(payload) => {
                            let req = DownloadRequest {
                                url: payload.url,
                                save_dir: None,
                                filename: payload.filename,
                                referrer_page_url: payload.referrer_page_url,
                                headers: payload.headers,
                                max_connections: None,
                                speed_limit_bps: None,
                                expected_checksum: None,
                            };
                            match eng.add_download(req).await {
                                Ok(rec) => {
                                    let _ = eng.start_background(&rec.id);
                                    let out = serde_json::json!({
                                        "ok": true,
                                        "download_id": rec.id,
                                        "filename": rec.filename,
                                    })
                                    .to_string();
                                    write_json(&mut socket, 200, &out).await;
                                }
                                Err(err) => {
                                    let out = serde_json::json!({
                                        "ok": false,
                                        "error": err.to_string(),
                                    })
                                    .to_string();
                                    write_json(&mut socket, 400, &out).await;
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

async fn write_json(socket: &mut tokio::net::TcpStream, status: u16, body: &str) {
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
