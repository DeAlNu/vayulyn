//! `vayulyn-native-host` — Minimal `stdio` Native Messaging bridge for Chrome, Edge, and Firefox.
//!
//! Follows the official browser Native Messaging framing specification:
//! each message is prefixed by a 4-byte little-endian `u32` length followed by
//! UTF-8 JSON bytes (capped at 1 MiB to guard against memory exhaustion).

use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// Default local loopback companion port exposed by Vayulyn Desktop.
pub const COMPANION_PORT: u16 = 47_892;

/// Maximum allowed Native Messaging frame size (1 MiB, per browser spec).
pub const MAX_MESSAGE_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum HostRequest {
    Ping,
    Enqueue {
        url: String,
        filename: Option<String>,
        referrer_page_url: Option<String>,
        #[serde(default)]
        headers: BTreeMap<String, String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HostResponse {
    pub ok: bool,
    pub version: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download_id: Option<String>,
}

/// Reads a single length-prefixed Native Messaging JSON frame from `reader`.
pub fn read_native_message<R: Read>(reader: &mut R) -> io::Result<Option<HostRequest>> {
    let mut len_buf = [0u8; 4];
    match reader.read_exact(&mut len_buf) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(err) => return Err(err),
    }

    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_MESSAGE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid native message frame length: {len}"),
        ));
    }

    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload)?;
    let req = serde_json::from_slice::<HostRequest>(&payload)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    Ok(Some(req))
}

/// Writes a single length-prefixed Native Messaging JSON frame to `writer`.
pub fn write_native_message<W: Write>(writer: &mut W, resp: &HostResponse) -> io::Result<()> {
    let bytes =
        serde_json::to_vec(resp).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let len = u32::try_from(bytes.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "response too large"))?;
    writer.write_all(&len.to_le_bytes())?;
    writer.write_all(&bytes)?;
    writer.flush()
}

/// Generates a Chromium/Edge Native Messaging host manifest JSON string.
#[must_use]
pub fn chromium_manifest_json(host_exe_path: &str, allowed_extension_id: &str) -> String {
    serde_json::to_string_pretty(&serde_json::json!({
        "name": "io.github.dealnu.vayulyn",
        "description": "Vayulyn Download Manager Native Messaging Host",
        "path": host_exe_path,
        "type": "stdio",
        "allowed_origins": [
            format!("chrome-extension://{allowed_extension_id}/")
        ]
    }))
    .unwrap_or_default()
}

async fn forward_to_companion(req: &HostRequest) -> HostResponse {
    let version = env!("CARGO_PKG_VERSION").to_string();
    match req {
        HostRequest::Ping => HostResponse {
            ok: true,
            version,
            message: "vayulyn-native-host ready".to_string(),
            download_id: None,
        },
        HostRequest::Enqueue {
            url,
            filename,
            referrer_page_url,
            headers,
        } => {
            let body = serde_json::json!({
                "url": url,
                "filename": filename,
                "referrer_page_url": referrer_page_url,
                "headers": headers,
            })
            .to_string();

            match post_local_companion("/api/v1/enqueue", &body).await {
                Ok(id) => HostResponse {
                    ok: true,
                    version,
                    message: "Dispatched to Vayulyn Desktop".to_string(),
                    download_id: Some(id),
                },
                Err(err) => HostResponse {
                    ok: false,
                    version,
                    message: format!("Vayulyn Desktop companion unavailable: {err}"),
                    download_id: None,
                },
            }
        }
    }
}

async fn post_local_companion(path: &str, json_body: &str) -> io::Result<String> {
    let mut stream = TcpStream::connect(("127.0.0.1", COMPANION_PORT)).await?;
    let http_req = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{COMPANION_PORT}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json_body}",
        json_body.len()
    );
    stream.write_all(http_req.as_bytes()).await?;
    let mut resp_buf = Vec::new();
    stream.read_to_end(&mut resp_buf).await?;
    let text = String::from_utf8_lossy(&resp_buf);
    let body = text.split_once("\r\n\r\n").map_or("", |(_, b)| b.trim());
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(body) {
        if let Some(id) = v.get("download_id").and_then(|x| x.as_str()) {
            return Ok(id.to_string());
        }
    }
    Ok("queued".to_string())
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--print-manifest") {
        let exe = std::env::current_exe()
            .unwrap_or_else(|_| PathBuf::from("vayulyn-native-host.exe"))
            .to_string_lossy()
            .into_owned();
        let ext_id = args
            .windows(2)
            .find(|w| w[0] == "--extension-id")
            .map_or("REPLACE_WITH_EXTENSION_ID", |w| w[1].as_str());
        println!("{}", chromium_manifest_json(&exe, ext_id));
        return;
    }

    let mut stdin = io::stdin().lock();
    let mut stdout = io::stdout().lock();

    while let Ok(Some(req)) = read_native_message(&mut stdin) {
        let resp = forward_to_companion(&req).await;
        if write_native_message(&mut stdout, &resp).is_err() {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_messaging_framing_roundtrip() {
        let req = HostRequest::Enqueue {
            url: "https://cdn.example.com/archive.zip".to_string(),
            filename: Some("archive.zip".to_string()),
            referrer_page_url: Some("https://example.com/dl".to_string()),
            headers: BTreeMap::from([("Cookie".to_string(), "sid=abc".to_string())]),
        };

        let payload = serde_json::to_vec(&req).expect("serialize");
        let len = u32::try_from(payload.len()).expect("len u32");
        let mut wire = Vec::new();
        wire.extend_from_slice(&len.to_le_bytes());
        wire.extend_from_slice(&payload);

        let mut cursor = io::Cursor::new(wire);
        let decoded = read_native_message(&mut cursor)
            .expect("decode")
            .expect("some request");
        assert_eq!(decoded, req);
    }

    #[test]
    fn rejects_oversized_native_message_frames() {
        let bogus_len = u32::try_from(MAX_MESSAGE_BYTES + 1).expect("u32");
        let mut cursor = io::Cursor::new(bogus_len.to_le_bytes());
        let res = read_native_message(&mut cursor);
        assert!(res.is_err());
    }
}
