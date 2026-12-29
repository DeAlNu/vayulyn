//! End-to-End Torture Test Suite for `vayulyn-core`.
//!
//! Spins up deterministic in-process mock HTTP/1.1 servers to validate absolute
//! reliability under real-world failure modes:
//! 1. Multi-segment Dynamic Bisection + bit-for-bit SHA-256 verification.
//! 2. Graceful single-stream fallback (no `Accept-Ranges`, no `Content-Length`).
//! 3. HTTP `302` redirect + malicious `Content-Disposition` traversal neutralization.
//! 4. Brutal mid-stream TCP connection drops -> automatic recovery & exact SHA-256.
//! 5. HTTP `429 Too Many Requests` -> AIMD backoff & clean completion.
//! 6. Pause / simulated process crash -> SQLite WAL resume on fresh `DownloadEngine`.
//! 7. Server `ETag` change during pause -> resume consistency guard rejects corruption.
//! 8. HTTP `403` expired link -> One-Click Smart Link Refresh resumes to exact SHA-256.
//! 9. Checksum mismatch -> fails cleanly without finalizing corrupted output file.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use vayulyn_core::{
    compute_file_checksum, ChecksumAlgorithm, DownloadEngine, DownloadRequest, DownloadStatus,
    EngineConfig, ExpectedChecksum, VayulynError,
};

#[derive(Clone)]
struct MockBehavior {
    payload: Arc<Vec<u8>>,
    supports_range: bool,
    advertise_length: bool,
    etag: Arc<Mutex<Option<String>>>,
    content_disposition: Option<String>,
    /// Number of initial GET requests that return `429 Too Many Requests`.
    fail_429_count: Arc<AtomicUsize>,
    /// Number of initial GET requests that drop the TCP socket mid-stream.
    drop_midstream_count: Arc<AtomicUsize>,
    /// When true, `/expired` returns `403 Forbidden`.
    expire_old_path: Arc<AtomicBool>,
    /// Optional per-chunk delay in milliseconds (to make pause/resume deterministic).
    chunk_delay_ms: u64,
}

impl MockBehavior {
    fn standard(size: usize) -> Self {
        let payload = deterministic_payload(size);
        Self {
            payload: Arc::new(payload),
            supports_range: true,
            advertise_length: true,
            etag: Arc::new(Mutex::new(Some("\"vayulyn-etag-v1\"".to_string()))),
            content_disposition: None,
            fail_429_count: Arc::new(AtomicUsize::new(0)),
            drop_midstream_count: Arc::new(AtomicUsize::new(0)),
            expire_old_path: Arc::new(AtomicBool::new(false)),
            chunk_delay_ms: 0,
        }
    }

    fn sha256_hex(&self) -> String {
        let mut h = Sha256::new();
        h.update(&*self.payload);
        hex::encode(h.finalize())
    }
}

fn deterministic_payload(size: usize) -> Vec<u8> {
    let mut buf = Vec::with_capacity(size);
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    for _ in 0..size {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        buf.push((state >> 56) as u8);
    }
    buf
}

fn temp_workspace(tag: &str) -> (PathBuf, EngineConfig) {
    let dir = std::env::temp_dir().join(format!("vayulyn-e2e-{tag}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    let cfg = EngineConfig {
        default_download_dir: dir.join("downloads"),
        database_path: dir.join("state.db"),
        default_max_connections: 6,
        min_split_bytes: 32 * 1024,
        max_retries_per_segment: 6,
        connect_timeout_secs: 5,
        read_timeout_secs: 5,
        use_system_proxy: false,
        ..EngineConfig::default()
    };
    (dir, cfg)
}

#[allow(clippy::too_many_lines)]
async fn spawn_mock_server(behavior: MockBehavior) -> String {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind local mock port");
    let addr = listener.local_addr().expect("local addr");

    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let b = behavior.clone();
            tokio::spawn(async move {
                let mut req_buf = vec![0u8; 8192];
                let Ok(n) = socket.read(&mut req_buf).await else {
                    return;
                };
                if n == 0 {
                    return;
                }
                let req_text = String::from_utf8_lossy(&req_buf[..n]);
                let mut lines = req_text.lines();
                let Some(first_line) = lines.next() else {
                    return;
                };
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("GET");
                let path = parts.next().unwrap_or("/");

                let mut range_header: Option<String> = None;
                for line in lines {
                    if let Some((k, v)) = line.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("range") {
                            range_header = Some(v.trim().to_string());
                        }
                    }
                }

                // Redirect test route
                if path == "/redirect" {
                    let resp = "HTTP/1.1 302 Found\r\nLocation: /file.bin\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = socket.write_all(resp.as_bytes()).await;
                    return;
                }

                // Expired link route
                if path == "/expired" && b.expire_old_path.load(Ordering::SeqCst) {
                    let resp =
                        "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = socket.write_all(resp.as_bytes()).await;
                    return;
                }

                // Simulate 429 rate-limiting on GET requests
                if method == "GET"
                    && range_header.as_deref() != Some("bytes=0-0")
                    && decrement_if_positive(&b.fail_429_count)
                {
                    let resp = "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 0\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = socket.write_all(resp.as_bytes()).await;
                    return;
                }

                let total = b.payload.len();
                let etag_header = b
                    .etag
                    .lock()
                    .ok()
                    .and_then(|g| g.clone())
                    .map_or_default(|e| format!("ETag: {e}\r\n"));
                let cd_header = b
                    .content_disposition
                    .as_ref()
                    .map_or_default(|cd| format!("Content-Disposition: {cd}\r\n"));

                if method == "HEAD" {
                    let ar = if b.supports_range {
                        "Accept-Ranges: bytes\r\n"
                    } else {
                        "Accept-Ranges: none\r\n"
                    };
                    let cl = if b.advertise_length {
                        format!("Content-Length: {total}\r\n")
                    } else {
                        String::new()
                    };
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\n{ar}{cl}{etag_header}{cd_header}Content-Type: application/octet-stream\r\nConnection: close\r\n\r\n"
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                    return;
                }

                let (status_line, start, end, extra_range) = if b.supports_range {
                    if let Some(rh) = range_header.as_deref() {
                        if let Some((s, e)) = parse_byte_range(rh, total) {
                            (
                                    "HTTP/1.1 206 Partial Content",
                                    s,
                                    e,
                                    format!(
                                        "Accept-Ranges: bytes\r\nContent-Range: bytes {s}-{e}/{total}\r\n"
                                    ),
                                )
                        } else {
                            (
                                "HTTP/1.1 200 OK",
                                0,
                                total.saturating_sub(1),
                                "Accept-Ranges: bytes\r\n".to_string(),
                            )
                        }
                    } else {
                        (
                            "HTTP/1.1 200 OK",
                            0,
                            total.saturating_sub(1),
                            "Accept-Ranges: bytes\r\n".to_string(),
                        )
                    }
                } else {
                    ("HTTP/1.1 200 OK", 0, total.saturating_sub(1), String::new())
                };

                let slice = if total == 0 {
                    &[][..]
                } else {
                    &b.payload[start..=end]
                };

                let cl = if b.advertise_length || b.supports_range {
                    format!("Content-Length: {}\r\n", slice.len())
                } else {
                    String::new()
                };

                let header = format!(
                    "{status_line}\r\n{extra_range}{cl}{etag_header}{cd_header}Content-Type: application/octet-stream\r\nConnection: close\r\n\r\n"
                );
                if socket.write_all(header.as_bytes()).await.is_err() {
                    return;
                }

                // Decide if this connection should drop brutally mid-stream.
                let drop_this = range_header.as_deref() != Some("bytes=0-0")
                    && slice.len() > 8192
                    && decrement_if_positive(&b.drop_midstream_count);

                let send_len = if drop_this {
                    slice.len() / 3
                } else {
                    slice.len()
                };
                for chunk in slice[..send_len].chunks(16 * 1024) {
                    if socket.write_all(chunk).await.is_err() {
                        return;
                    }
                    if b.chunk_delay_ms > 0 {
                        tokio::time::sleep(Duration::from_millis(b.chunk_delay_ms)).await;
                    }
                }
                let _ = socket.shutdown().await;
            });
        }
    });

    format!("http://{addr}")
}

fn decrement_if_positive(counter: &AtomicUsize) -> bool {
    loop {
        let cur = counter.load(Ordering::SeqCst);
        if cur == 0 {
            return false;
        }
        if counter
            .compare_exchange_weak(cur, cur - 1, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            return true;
        }
    }
}

fn parse_byte_range(header: &str, total: usize) -> Option<(usize, usize)> {
    let rest = header.strip_prefix("bytes=")?;
    let (s_str, e_str) = rest.split_once('-')?;
    let start = s_str.trim().parse::<usize>().ok()?;
    let end = if e_str.trim().is_empty() {
        total.saturating_sub(1)
    } else {
        e_str
            .trim()
            .parse::<usize>()
            .ok()?
            .min(total.saturating_sub(1))
    };
    if start <= end && start < total {
        Some((start, end))
    } else {
        None
    }
}

#[tokio::test]
async fn e2e_multi_segment_dynamic_bisection_matches_sha256() {
    let behavior = MockBehavior::standard(1_536 * 1024); // 1.5 MiB
    let expected_sha = behavior.sha256_hex();
    let base = spawn_mock_server(behavior).await;

    let (dir, cfg) = temp_workspace("multiseg");
    let engine = DownloadEngine::new(cfg).expect("init engine");

    let mut req = DownloadRequest::new(format!("{base}/archive.tar.gz"));
    req.expected_checksum = Some(ExpectedChecksum {
        algorithm: ChecksumAlgorithm::Sha256,
        hex_digest: expected_sha.clone(),
    });

    let done = engine
        .download_now(req)
        .await
        .expect("download should succeed");
    assert_eq!(done.status, DownloadStatus::Completed);
    assert_eq!(
        done.verified_checksum.as_deref(),
        Some(expected_sha.as_str())
    );
    assert!(done.final_path.exists());
    assert!(!done.part_path.exists());

    let segments = engine.get_segments(&done.id).expect("load segments");
    assert!(
        segments.len() >= 2,
        "expected dynamic bisection into multiple segments"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn e2e_single_stream_fallback_when_no_range_and_unknown_length() {
    let mut behavior = MockBehavior::standard(300 * 1024);
    behavior.supports_range = false;
    behavior.advertise_length = false;
    let expected_sha = behavior.sha256_hex();
    let base = spawn_mock_server(behavior).await;

    let (dir, cfg) = temp_workspace("single");
    let engine = DownloadEngine::new(cfg).expect("init engine");

    let done = engine
        .download_now(DownloadRequest::new(format!("{base}/stream.bin")))
        .await
        .expect("single stream fallback should succeed");

    let actual_sha = compute_file_checksum(&done.final_path, ChecksumAlgorithm::Sha256)
        .await
        .expect("sha256");
    assert_eq!(actual_sha, expected_sha);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn e2e_redirect_and_malicious_content_disposition_sanitized() {
    let mut behavior = MockBehavior::standard(128 * 1024);
    behavior.content_disposition =
        Some(r#"attachment; filename="../../Windows/System32/CON.zip""#.to_string());
    let expected_sha = behavior.sha256_hex();
    let base = spawn_mock_server(behavior).await;

    let (dir, cfg) = temp_workspace("redirect");
    let engine = DownloadEngine::new(cfg).expect("init engine");

    let done = engine
        .download_now(DownloadRequest::new(format!("{base}/redirect")))
        .await
        .expect("redirect download should succeed");

    assert_eq!(done.filename, "_CON.zip");
    assert!(done.final_path.starts_with(dir.join("downloads")));
    let actual_sha = compute_file_checksum(&done.final_path, ChecksumAlgorithm::Sha256)
        .await
        .expect("sha256");
    assert_eq!(actual_sha, expected_sha);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn e2e_mid_stream_socket_drop_recovers_automatically() {
    let behavior = MockBehavior::standard(512 * 1024);
    behavior.drop_midstream_count.store(2, Ordering::SeqCst);
    let expected_sha = behavior.sha256_hex();
    let base = spawn_mock_server(behavior).await;

    let (dir, cfg) = temp_workspace("drop");
    let engine = DownloadEngine::new(cfg).expect("init engine");

    let done = engine
        .download_now(DownloadRequest::new(format!("{base}/flaky.bin")))
        .await
        .expect("engine should recover from mid-stream socket drops");

    let actual_sha = compute_file_checksum(&done.final_path, ChecksumAlgorithm::Sha256)
        .await
        .expect("sha256");
    assert_eq!(actual_sha, expected_sha);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn e2e_http_429_rate_limit_triggers_aimd_backoff_and_succeeds() {
    let behavior = MockBehavior::standard(512 * 1024);
    behavior.fail_429_count.store(2, Ordering::SeqCst);
    let expected_sha = behavior.sha256_hex();
    let base = spawn_mock_server(behavior).await;

    let (dir, cfg) = temp_workspace("ratelimit");
    let engine = DownloadEngine::new(cfg).expect("init engine");

    let done = engine
        .download_now(DownloadRequest::new(format!("{base}/limited.bin")))
        .await
        .expect("engine should survive 429 rate-limit responses");

    let actual_sha = compute_file_checksum(&done.final_path, ChecksumAlgorithm::Sha256)
        .await
        .expect("sha256");
    assert_eq!(actual_sha, expected_sha);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn e2e_pause_crash_and_resume_across_engine_restart_matches_sha256() {
    let mut behavior = MockBehavior::standard(512 * 1024);
    behavior.chunk_delay_ms = 25;
    let expected_sha = behavior.sha256_hex();
    let base = spawn_mock_server(behavior).await;

    let (dir, cfg) = temp_workspace("resume");
    let engine1 = DownloadEngine::new(cfg.clone()).expect("init engine 1");

    let rec = engine1
        .add_download(DownloadRequest::new(format!("{base}/resumable.iso")))
        .await
        .expect("add download");

    let e1_clone = engine1.clone();
    let id = rec.id.clone();
    let pause_trigger = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(120)).await;
        let _ = e1_clone.pause(&id).await;
    });

    let first_run = engine1.start_and_wait(&rec.id).await;
    let _ = pause_trigger.await;
    assert!(
        matches!(first_run, Err(VayulynError::Paused)),
        "expected pause signal to interrupt download cleanly"
    );

    // Drop engine1 completely to simulate closing/restarting the application.
    drop(engine1);

    // Boot a brand-new engine pointing at the exact same SQLite WAL database.
    let engine2 = DownloadEngine::new(cfg).expect("init engine 2");
    let resumed = engine2
        .start_and_wait(&rec.id)
        .await
        .expect("resume across engine restart should succeed");

    assert_eq!(resumed.status, DownloadStatus::Completed);
    let actual_sha = compute_file_checksum(&resumed.final_path, ChecksumAlgorithm::Sha256)
        .await
        .expect("sha256");
    assert_eq!(actual_sha, expected_sha);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn e2e_resume_detects_etag_change_and_prevents_silent_corruption() {
    let mut behavior = MockBehavior::standard(512 * 1024);
    behavior.chunk_delay_ms = 25;
    let etag_handle = Arc::clone(&behavior.etag);
    let base = spawn_mock_server(behavior).await;

    let (dir, cfg) = temp_workspace("etag");
    let engine = DownloadEngine::new(cfg).expect("init engine");

    let rec = engine
        .add_download(DownloadRequest::new(format!("{base}/changing.bin")))
        .await
        .expect("add download");

    let e_clone = engine.clone();
    let id = rec.id.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(120)).await;
        let _ = e_clone.pause(&id).await;
    });

    let _ = engine.start_and_wait(&rec.id).await;

    // Server silently replaces the file with a new ETag while download is paused.
    *etag_handle.lock().expect("lock etag") = Some("\"vayulyn-etag-v2-changed\"".to_string());

    let resume_res = engine.start_and_wait(&rec.id).await;
    assert!(
        matches!(resume_res, Err(VayulynError::RemoteFileChanged { .. })),
        "resume must reject changed ETag to prevent silent file corruption"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn e2e_expired_link_403_and_smart_link_refresh_resumes_cleanly() {
    let mut behavior = MockBehavior::standard(512 * 1024);
    behavior.chunk_delay_ms = 25;
    let expire_flag = Arc::clone(&behavior.expire_old_path);
    let expected_sha = behavior.sha256_hex();
    let base = spawn_mock_server(behavior).await;

    let (dir, cfg) = temp_workspace("refresh");
    let engine = DownloadEngine::new(cfg).expect("init engine");

    let rec = engine
        .add_download(DownloadRequest::new(format!("{base}/expired")))
        .await
        .expect("add download");

    let e_clone = engine.clone();
    let id = rec.id.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(120)).await;
        let _ = e_clone.pause(&id).await;
    });
    let _ = engine.start_and_wait(&rec.id).await;

    // Expire the original signed link.
    expire_flag.store(true, Ordering::SeqCst);
    let expired_res = engine.start_and_wait(&rec.id).await;
    assert!(matches!(expired_res, Err(VayulynError::LinkExpired { .. })));

    // Use One-Click Smart Link Refresh to swap in a fresh signed URL.
    engine
        .refresh_link(&rec.id, &format!("{base}/fresh-token"), None)
        .await
        .expect("refresh link");

    let done = engine
        .start_and_wait(&rec.id)
        .await
        .expect("resuming after link refresh should succeed");
    assert_eq!(done.status, DownloadStatus::Completed);
    let actual_sha = compute_file_checksum(&done.final_path, ChecksumAlgorithm::Sha256)
        .await
        .expect("sha256");
    assert_eq!(actual_sha, expected_sha);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn e2e_checksum_mismatch_keeps_part_unfinalized_and_fails() {
    let behavior = MockBehavior::standard(128 * 1024);
    let base = spawn_mock_server(behavior).await;

    let (dir, cfg) = temp_workspace("badhash");
    let engine = DownloadEngine::new(cfg).expect("init engine");

    let mut req = DownloadRequest::new(format!("{base}/corrupt.bin"));
    req.expected_checksum = Some(ExpectedChecksum {
        algorithm: ChecksumAlgorithm::Sha256,
        hex_digest: "deadbeef".repeat(8),
    });

    let res = engine.download_now(req).await;
    assert!(matches!(res, Err(VayulynError::ChecksumMismatch { .. })));
    assert!(!dir.join("downloads").join("corrupt.bin").exists());

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn e2e_hls_master_to_media_parallel_segments_matches_sha256() {
    let seg_data: Vec<Vec<u8>> = (0..6)
        .map(|i| vec![u8::try_from(i + 10).expect("u8"); 16 * 1024])
        .collect();
    let mut expected_concat = Vec::new();
    for s in &seg_data {
        expected_concat.extend_from_slice(s);
    }
    let mut hasher = Sha256::new();
    hasher.update(&expected_concat);
    let expected_sha = hex::encode(hasher.finalize());

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind hls mock");
    let addr = listener.local_addr().expect("addr");
    let segs_arc = Arc::new(seg_data);

    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let segs = Arc::clone(&segs_arc);
            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                let Ok(n) = socket.read(&mut buf).await else {
                    return;
                };
                let first = String::from_utf8_lossy(&buf[..n]);
                let path = first
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");

                let (ctype, body): (&str, Vec<u8>) = match path {
                    "/master.m3u8" => (
                        "application/vnd.apple.mpegurl",
                        b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=800000\nlow.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=4000000\nhigh/index.m3u8\n".to_vec(),
                    ),
                    "/high/index.m3u8" => (
                        "application/vnd.apple.mpegurl",
                        b"#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4.0,\ns0.ts\n#EXTINF:4.0,\ns1.ts\n#EXTINF:4.0,\ns2.ts\n#EXTINF:4.0,\ns3.ts\n#EXTINF:4.0,\ns4.ts\n#EXTINF:4.0,\ns5.ts\n#EXT-X-ENDLIST\n".to_vec(),
                    ),
                    p if p.starts_with("/high/s")
                        && std::path::Path::new(p)
                            .extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("ts")) =>
                    {
                        let idx = p
                            .trim_start_matches("/high/s")
                            .trim_end_matches(".ts")
                            .parse::<usize>()
                            .unwrap_or(0);
                        ("video/mp2t", segs[idx].clone())
                    }
                    _ => ("text/plain", b"not found".to_vec()),
                };

                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(resp.as_bytes()).await;
                let _ = socket.write_all(&body).await;
            });
        }
    });

    let dir = std::env::temp_dir().join(format!("vayulyn-hls-{}", uuid::Uuid::new_v4()));
    let client = reqwest::Client::builder()
        .no_proxy()
        .build()
        .expect("hls client");

    let saved = vayulyn_core::hls::download_hls_stream(
        &client,
        &format!("http://{addr}/master.m3u8"),
        &std::collections::BTreeMap::new(),
        &dir,
        "stream_1080p.ts",
        4,
    )
    .await
    .expect("hls download should succeed");

    let actual_sha = compute_file_checksum(&saved, ChecksumAlgorithm::Sha256)
        .await
        .expect("sha256");
    assert_eq!(actual_sha, expected_sha);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn e2e_multi_mirror_failover_selects_healthy_mirror_and_matches_sha256() {
    let healthy_behavior = MockBehavior::standard(256 * 1024);
    let expected_sha = healthy_behavior.sha256_hex();
    let good_base = spawn_mock_server(healthy_behavior).await;

    // Spin up a dead mirror that immediately responds 503 Service Unavailable.
    let dead_listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind dead mirror");
    let dead_addr = dead_listener.local_addr().expect("dead addr");
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = dead_listener.accept().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                let _ = socket.read(&mut buf).await;
                let _ = socket
                    .write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .await;
            });
        }
    });

    let (dir, cfg) = temp_workspace("mirror");
    let engine = DownloadEngine::new(cfg).expect("init engine");

    let mirrors = vec![
        format!("http://{dead_addr}/release.iso"),
        format!("{good_base}/release.iso"),
    ];
    let done = vayulyn_core::mirror::download_with_mirrors(
        &engine,
        &mirrors,
        DownloadRequest::new(&mirrors[0]),
    )
    .await
    .expect("mirror failover should succeed via healthy mirror");

    let actual_sha = compute_file_checksum(&done.final_path, ChecksumAlgorithm::Sha256)
        .await
        .expect("sha256");
    assert_eq!(actual_sha, expected_sha);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn e2e_hoster_landing_page_batch_resolves_and_respects_dynamic_concurrency() {
    let payload: Vec<u8> = (0..(192 * 1024))
        .map(|i| u8::try_from((i * 17 + 5) % 251).expect("u8"))
        .collect();
    let mut hasher = Sha256::new();
    hasher.update(&payload);
    let expected_sha = hex::encode(hasher.finalize());
    let shared_payload = Arc::new(payload);

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind hoster mock");
    let addr = listener.local_addr().expect("addr");
    let base = format!("http://{addr}");
    let base_srv = base.clone();

    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let data = Arc::clone(&shared_payload);
            let host_base = base_srv.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let Ok(n) = socket.read(&mut buf).await else {
                    return;
                };
                if n == 0 {
                    return;
                }
                let req = String::from_utf8_lossy(&buf[..n]);
                let first_line = req.lines().next().unwrap_or("");
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("GET");
                let path = parts.next().unwrap_or("/");

                if path.starts_with("/dl/") {
                    let total = data.len();
                    let range_hdr = req
                        .lines()
                        .find(|l| l.to_ascii_lowercase().starts_with("range:"))
                        .and_then(|l| l.split_once(':').map(|(_, v)| v.trim().to_string()));
                    if let Some(rh) = range_hdr {
                        if let Some(spec) = rh.strip_prefix("bytes=") {
                            if let Some((s_str, e_str)) = spec.split_once('-') {
                                let start: usize = s_str.parse().unwrap_or(0);
                                let end: usize = e_str.parse().unwrap_or(total - 1).min(total - 1);
                                let slice = &data[start..=end];
                                let hdr = format!(
                                    "HTTP/1.1 206 Partial Content\r\nContent-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{end}/{total}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                    slice.len()
                                );
                                let _ = socket.write_all(hdr.as_bytes()).await;
                                if method != "HEAD" {
                                    let _ = socket.write_all(slice).await;
                                }
                                return;
                            }
                        }
                    }
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
                    );
                    let _ = socket.write_all(hdr.as_bytes()).await;
                    if method != "HEAD" {
                        let _ = socket.write_all(&data).await;
                    }
                } else {
                    let id = path.trim_start_matches('/');
                    let html = format!(
                        "<html><body><script>window.open(\"{host_base}/dl/{id}\", \"_self\");</script></body></html>"
                    );
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        html.len()
                    );
                    let _ = socket.write_all(hdr.as_bytes()).await;
                    if method != "HEAD" {
                        let _ = socket.write_all(html.as_bytes()).await;
                    }
                }
            });
        }
    });

    let (dir, mut cfg) = temp_workspace("hoster_batch");
    cfg.max_concurrent_downloads = 1;
    let engine = DownloadEngine::new(cfg).expect("init engine");
    engine.set_max_concurrent_downloads(2);
    assert_eq!(engine.max_concurrent_downloads(), 2);

    let urls = vec![
        format!("{base}/abc01#GamePack.part01.rar"),
        format!("{base}/abc02#GamePack.part02.rar"),
    ];

    let verified = vayulyn_core::batch::verify_batch_urls(
        &engine.http_client(),
        &urls,
        &std::collections::BTreeMap::new(),
        4,
        true,
    )
    .await;
    assert_eq!(verified.len(), 2);
    assert!(verified
        .iter()
        .all(|v| v.online && v.was_resolved && v.supports_range));
    assert_eq!(verified[0].filename, "GamePack.part01.rar");
    assert_eq!(verified[1].filename, "GamePack.part02.rar");

    let mut handles = Vec::new();
    for u in &urls {
        let rec = engine
            .queue_download_lazy(
                DownloadRequest::new(u),
                None,
                true,
                vayulyn_core::DuplicatePolicy::Skip,
            )
            .await
            .expect("queue lazy");
        let eng = engine.clone();
        let id = rec.id.clone();
        handles.push(tokio::spawn(async move { eng.start_and_wait(&id).await }));
    }

    for h in handles {
        let done = h.await.expect("join").expect("download ok");
        assert_eq!(done.status, DownloadStatus::Completed);
        let sha = compute_file_checksum(&done.final_path, ChecksumAlgorithm::Sha256)
            .await
            .expect("sha256");
        assert_eq!(sha, expected_sha);
    }

    // Re-queueing part01 with DuplicatePolicy::Skip must immediately complete without re-downloading.
    let skipped = engine
        .queue_download_lazy(
            DownloadRequest::new(&urls[0]),
            Some(192 * 1024),
            true,
            vayulyn_core::DuplicatePolicy::Skip,
        )
        .await
        .expect("queue skip");
    assert_eq!(skipped.status, DownloadStatus::Completed);

    let _ = std::fs::remove_dir_all(&dir);
}

fn sha256_bytes_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex::encode(h.finalize())
}

async fn read_req_header(socket: &mut tokio::net::TcpStream) -> Option<(String, String, String)> {
    let mut buf = vec![0u8; 8192];
    let n = socket.read(&mut buf).await.ok()?;
    if n == 0 {
        return None;
    }
    let text = String::from_utf8_lossy(&buf[..n]).into_owned();
    let first = text.lines().next()?;
    let mut parts = first.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();
    Some((method, path, text))
}

fn parse_range_header(raw_req: &str, total: usize) -> Option<(usize, usize)> {
    for line in raw_req.lines() {
        if line.to_ascii_lowercase().starts_with("range:") {
            let val = line.split_once(':')?.1.trim();
            if let Some(spec) = val.strip_prefix("bytes=") {
                let (s_str, e_str) = spec.split_once('-')?;
                let start = s_str.trim().parse::<usize>().ok()?;
                let end = if e_str.trim().is_empty() {
                    total.saturating_sub(1)
                } else {
                    e_str
                        .trim()
                        .parse::<usize>()
                        .ok()?
                        .min(total.saturating_sub(1))
                };
                if start <= end && start < total {
                    return Some((start, end));
                }
            }
        }
    }
    None
}

#[tokio::test]
async fn e2e_missing_part_file_on_resume_self_heals_cleanly() {
    let payload = deterministic_payload(256 * 1024);
    let expected_sha = sha256_bytes_hex(&payload);
    let total = payload.len();

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let url = format!("http://{addr}/selfheal.bin");

    tokio::spawn(async move {
        let data = Arc::new(payload);
        while let Ok((mut socket, _)) = listener.accept().await {
            let data = Arc::clone(&data);
            tokio::spawn(async move {
                let Some((method, _path, headers)) = read_req_header(&mut socket).await else {
                    return;
                };
                if let Some((start, end)) = parse_range_header(&headers, total) {
                    let slice = &data[start..=end];
                    let hdr = format!(
                        "HTTP/1.1 206 Partial Content\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{end}/{total}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        slice.len()
                    );
                    let _ = socket.write_all(hdr.as_bytes()).await;
                    if method != "HEAD" {
                        let _ = socket.write_all(slice).await;
                    }
                } else {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
                    );
                    let _ = socket.write_all(hdr.as_bytes()).await;
                    if method != "HEAD" {
                        let _ = socket.write_all(&data).await;
                    }
                }
            });
        }
    });

    let (dir, cfg) = temp_workspace("self_heal_part");
    let engine = DownloadEngine::new(cfg).expect("init engine");
    let mut req = DownloadRequest::new(&url);
    req.max_connections = Some(2);
    let rec = engine.add_download(req).await.expect("add download");

    // Seed fake stale segment checkpoints referencing a missing `.vayulyn.part` file.
    let stale_seg = vayulyn_core::Segment {
        id: 0,
        start: 0,
        end: (total as u64) - 1,
        downloaded: 64 * 1024,
        in_flight: 0,
        status: vayulyn_core::SegmentStatus::Pending,
    };
    let store = vayulyn_core::StateStore::open(&engine.config().database_path).expect("store");
    store
        .save_segments(&rec.id, &[stale_seg], 64 * 1024)
        .expect("save stale segment");
    assert!(!rec.part_path.exists());

    // Engine must self-heal, discard stale checkpoints, re-download cleanly, and match SHA-256.
    let done = engine.start_and_wait(&rec.id).await.expect("self-heal ok");
    assert_eq!(done.status, DownloadStatus::Completed);
    let actual_sha = compute_file_checksum(&done.final_path, ChecksumAlgorithm::Sha256)
        .await
        .expect("sha256");
    assert_eq!(actual_sha, expected_sha);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn e2e_runtime_config_hot_reload_updates_settings_without_restart() {
    let (dir, cfg) = temp_workspace("hot_reload");
    let engine = DownloadEngine::new(cfg).expect("init engine");

    // Invalid proxy URL must be rejected cleanly without mutating live config.
    let bad = engine.update_runtime_config(|c| {
        c.proxy_url = Some("ftp://bad-proxy:21".to_string());
        c.max_concurrent_downloads = 9;
    });
    assert!(bad.is_err());
    assert_eq!(engine.max_concurrent_downloads(), 3);
    assert!(engine.config().proxy_url.is_none());

    // Valid hot-reload updates concurrency, retries, timeouts, and speed limit live.
    engine
        .update_runtime_config(|c| {
            c.max_concurrent_downloads = 7;
            c.max_retries_per_segment = 12;
            c.read_timeout_secs = 45;
            c.global_speed_limit_bps = Some(512 * 1024);
            c.proxy_url = Some("socks5://127.0.0.1:1080".to_string());
        })
        .expect("valid hot-reload");

    assert_eq!(engine.max_concurrent_downloads(), 7);
    let snap = engine.config();
    assert_eq!(snap.max_retries_per_segment, 12);
    assert_eq!(snap.read_timeout_secs, 45);
    assert_eq!(snap.global_speed_limit_bps, Some(512 * 1024));
    assert_eq!(snap.proxy_url.as_deref(), Some("socks5://127.0.0.1:1080"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn e2e_stall_watchdog_recovers_from_hung_server_stream() {
    let payload = deterministic_payload(128 * 1024);
    let expected_sha = sha256_bytes_hex(&payload);
    let total = payload.len();

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let url = format!("http://{addr}/stall.bin");
    let get_count = Arc::new(AtomicUsize::new(0));
    let get_count_srv = Arc::clone(&get_count);

    tokio::spawn(async move {
        let data = Arc::new(payload);
        while let Ok((mut socket, _)) = listener.accept().await {
            let data = Arc::clone(&data);
            let get_count_srv = Arc::clone(&get_count_srv);
            tokio::spawn(async move {
                let Some((method, _path, headers)) = read_req_header(&mut socket).await else {
                    return;
                };
                if method == "HEAD" {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
                    );
                    let _ = socket.write_all(hdr.as_bytes()).await;
                    return;
                }
                let n = get_count_srv.fetch_add(1, Ordering::SeqCst);
                if let Some((start, end)) = parse_range_header(&headers, total) {
                    let slice = &data[start..=end];
                    let hdr = format!(
                        "HTTP/1.1 206 Partial Content\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{end}/{total}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        slice.len()
                    );
                    let _ = socket.write_all(hdr.as_bytes()).await;
                    if n == 0 {
                        // First data transfer hangs silently after sending half the slice.
                        let _ = socket.write_all(&slice[..slice.len() / 2]).await;
                        tokio::time::sleep(Duration::from_secs(10)).await;
                        return;
                    }
                    let _ = socket.write_all(slice).await;
                } else {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
                    );
                    let _ = socket.write_all(hdr.as_bytes()).await;
                    let _ = socket.write_all(&data).await;
                }
            });
        }
    });

    let (dir, mut cfg) = temp_workspace("stall_watchdog");
    cfg.read_timeout_secs = 2;
    cfg.max_retries_per_segment = 4;
    let engine = DownloadEngine::new(cfg).expect("init engine");
    let mut req = DownloadRequest::new(&url);
    req.max_connections = Some(1);
    let done = engine
        .download_now(req)
        .await
        .expect("should recover from hung stream");
    assert_eq!(done.status, DownloadStatus::Completed);
    assert!(
        get_count.load(Ordering::SeqCst) >= 2,
        "stall watchdog should have retried after hung response"
    );
    let actual_sha = compute_file_checksum(&done.final_path, ChecksumAlgorithm::Sha256)
        .await
        .expect("sha256");
    assert_eq!(actual_sha, expected_sha);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn e2e_pause_all_checkpoints_all_active_downloads_cleanly() {
    let total = 2 * 1024 * 1024usize;
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let url1 = format!("http://{addr}/slow1.bin");
    let url2 = format!("http://{addr}/slow2.bin");

    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            tokio::spawn(async move {
                let Some((method, _path, headers)) = read_req_header(&mut socket).await else {
                    return;
                };
                if method == "HEAD" {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
                    );
                    let _ = socket.write_all(hdr.as_bytes()).await;
                    return;
                }
                let (start, end) = parse_range_header(&headers, total).unwrap_or((0, total - 1));
                let len = end - start + 1;
                let hdr = format!(
                    "HTTP/1.1 206 Partial Content\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{end}/{total}\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n"
                );
                let _ = socket.write_all(hdr.as_bytes()).await;
                let chunk = vec![0xABu8; 32 * 1024];
                let mut sent = 0usize;
                while sent < len {
                    let to_send = chunk.len().min(len - sent);
                    if socket.write_all(&chunk[..to_send]).await.is_err() {
                        break;
                    }
                    sent += to_send;
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
            });
        }
    });

    let (dir, cfg) = temp_workspace("pause_all");
    let engine = DownloadEngine::new(cfg).expect("init engine");
    let r1 = engine
        .add_download(DownloadRequest::new(&url1))
        .await
        .expect("add 1");
    let r2 = engine
        .add_download(DownloadRequest::new(&url2))
        .await
        .expect("add 2");

    engine.start_background(&r1.id).expect("start 1");
    engine.start_background(&r2.id).expect("start 2");
    tokio::time::sleep(Duration::from_millis(300)).await;

    assert!(engine.active_count().await >= 2);
    let paused = engine.pause_all().await;
    assert!(paused >= 2);
    assert_eq!(engine.active_count().await, 0);

    let s1 = engine
        .get_download(&r1.id)
        .expect("get 1")
        .expect("exists 1");
    let s2 = engine
        .get_download(&r2.id)
        .expect("get 2")
        .expect("exists 2");
    assert_eq!(s1.status, DownloadStatus::Paused);
    assert_eq!(s2.status, DownloadStatus::Paused);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn e2e_html_error_page_mid_download_rejected_without_corrupting_file() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let url = format!("http://{addr}/game.part01.rar");

    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            tokio::spawn(async move {
                let Some((method, _path, _headers)) = read_req_header(&mut socket).await else {
                    return;
                };
                if method == "HEAD" {
                    let hdr = "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\nContent-Length: 1024\r\nConnection: close\r\n\r\n";
                    let _ = socket.write_all(hdr.as_bytes()).await;
                    return;
                }
                let body = "<html><body><h1>403 Limit Reached</h1></body></html>";
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(hdr.as_bytes()).await;
                let _ = socket.write_all(body.as_bytes()).await;
            });
        }
    });

    let (dir, cfg) = temp_workspace("html_mid_dl");
    let engine = DownloadEngine::new(cfg).expect("init engine");
    let mut req = DownloadRequest::new(&url);
    req.max_connections = Some(1);
    let rec = engine.add_download(req).await.expect("add");
    let err = engine
        .start_and_wait(&rec.id)
        .await
        .expect_err("must reject HTML error page instead of corrupting .rar");
    assert!(matches!(err, VayulynError::UnexpectedHtmlResponse { .. }));
    assert!(!rec.final_path.exists());

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn e2e_lying_range_server_downgrades_to_single_stream_and_matches_sha256() {
    let payload = deterministic_payload(128 * 1024);
    let expected_sha = sha256_bytes_hex(&payload);
    let total = payload.len();

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let url = format!("http://{addr}/lying_range.bin");

    tokio::spawn(async move {
        let data = Arc::new(payload);
        while let Ok((mut socket, _)) = listener.accept().await {
            let data = Arc::clone(&data);
            tokio::spawn(async move {
                let Some((method, _path, _headers)) = read_req_header(&mut socket).await else {
                    return;
                };
                if method == "HEAD" {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
                    );
                    let _ = socket.write_all(hdr.as_bytes()).await;
                    return;
                }
                // Deliberately ignore Range header on data GETs and always reply with 200 OK full body.
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
                );
                let _ = socket.write_all(hdr.as_bytes()).await;
                let _ = socket.write_all(&data).await;
            });
        }
    });

    let (dir, cfg) = temp_workspace("lying_range");
    let engine = DownloadEngine::new(cfg).expect("init engine");
    let mut req = DownloadRequest::new(&url);
    req.max_connections = Some(4);
    let done = engine
        .download_now(req)
        .await
        .expect("should downgrade to single stream and succeed");
    assert_eq!(done.status, DownloadStatus::Completed);
    assert!(!done.supports_range);
    let actual_sha = compute_file_checksum(&done.final_path, ChecksumAlgorithm::Sha256)
        .await
        .expect("sha256");
    assert_eq!(actual_sha, expected_sha);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn e2e_domain_session_headers_propagate_to_verify_and_download() {
    let payload = deterministic_payload(96 * 1024);
    let expected_sha = sha256_bytes_hex(&payload);
    let total = payload.len();

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let base = format!("http://{addr}");
    let url = format!("{base}/protected1#Archive.part01.rar");

    tokio::spawn(async move {
        let data = Arc::new(payload);
        while let Ok((mut socket, _)) = listener.accept().await {
            let data = Arc::clone(&data);
            tokio::spawn(async move {
                let Some((method, path, raw_req)) = read_req_header(&mut socket).await else {
                    return;
                };
                let has_cookie = raw_req
                    .to_ascii_lowercase()
                    .contains("cf_clearance=verified123");
                if !has_cookie {
                    let body =
                        "<html><title>Just a moment...</title><div class=\"cf-turnstile\"></div></html>";
                    let hdr = format!(
                        "HTTP/1.1 403 Forbidden\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = socket.write_all(hdr.as_bytes()).await;
                    if method != "HEAD" {
                        let _ = socket.write_all(body.as_bytes()).await;
                    }
                    return;
                }
                if path.starts_with("/dl/") {
                    if let Some((start, end)) = parse_range_header(&raw_req, total) {
                        let slice = &data[start..=end];
                        let hdr = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{end}/{total}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            slice.len()
                        );
                        let _ = socket.write_all(hdr.as_bytes()).await;
                        if method != "HEAD" {
                            let _ = socket.write_all(slice).await;
                        }
                        return;
                    }
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
                    );
                    let _ = socket.write_all(hdr.as_bytes()).await;
                    if method != "HEAD" {
                        let _ = socket.write_all(&data).await;
                    }
                } else {
                    let html = format!(
                        "<html><body><script>window.open(\"http://{addr}/dl/file1\", \"_self\");</script></body></html>"
                    );
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        html.len()
                    );
                    let _ = socket.write_all(hdr.as_bytes()).await;
                    if method != "HEAD" {
                        let _ = socket.write_all(html.as_bytes()).await;
                    }
                }
            });
        }
    });

    let (dir, cfg) = temp_workspace("domain_session");
    let engine = DownloadEngine::new(cfg).expect("init engine");

    // Without synced session cookie, verify reports needs_browser (CAPTCHA).
    let before = engine
        .verify_batch_urls(
            std::slice::from_ref(&url),
            &std::collections::BTreeMap::new(),
            2,
            true,
        )
        .await;
    assert_eq!(before.len(), 1);
    assert!(!before[0].online);
    assert!(before[0].needs_browser);

    // Sync user's legitimate browser session for this host.
    let mut sess_hdrs = std::collections::BTreeMap::new();
    sess_hdrs.insert("Cookie".to_string(), "cf_clearance=verified123".to_string());
    engine.set_domain_session(&addr.ip().to_string(), sess_hdrs);

    // Both batch verification and download now succeed seamlessly!
    let after = engine
        .verify_batch_urls(
            std::slice::from_ref(&url),
            &std::collections::BTreeMap::new(),
            2,
            true,
        )
        .await;
    assert!(after[0].online);
    assert!(after[0].was_resolved);

    let done = engine
        .download_now(DownloadRequest::new(&url))
        .await
        .expect("download with synced session");
    assert_eq!(done.status, DownloadStatus::Completed);
    let actual_sha = compute_file_checksum(&done.final_path, ChecksumAlgorithm::Sha256)
        .await
        .expect("sha256");
    assert_eq!(actual_sha, expected_sha);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn e2e_batch_verify_captcha_circuit_breaker_short_circuits_same_host() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = Arc::clone(&hits);

    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let hits_srv = Arc::clone(&hits_srv);
            tokio::spawn(async move {
                let Some((method, _path, _raw_req)) = read_req_header(&mut socket).await else {
                    return;
                };
                hits_srv.fetch_add(1, Ordering::SeqCst);
                let body =
                    "<html><title>Just a moment...</title><div class=\"cf-turnstile\"></div></html>";
                let hdr = format!(
                    "HTTP/1.1 403 Forbidden\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(hdr.as_bytes()).await;
                if method != "HEAD" {
                    let _ = socket.write_all(body.as_bytes()).await;
                }
            });
        }
    });

    let (dir, cfg) = temp_workspace("captcha_breaker");
    let engine = DownloadEngine::new(cfg).expect("init engine");
    let urls: Vec<String> = (1..=8)
        .map(|i| format!("http://{addr}/id{i}#Pack.part{i:02}.rar"))
        .collect();

    let results = engine
        .verify_batch_urls(&urls, &std::collections::BTreeMap::new(), 1, true)
        .await;
    assert_eq!(results.len(), 8);
    assert!(results.iter().all(|r| r.needs_browser && !r.online));
    assert!(
        hits.load(Ordering::SeqCst) <= 4,
        "circuit-breaker should stop hammering host after 3 CAPTCHAs, got {} hits",
        hits.load(Ordering::SeqCst)
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn e2e_fifo_queue_never_skips_parts_under_concurrency() {
    let payload = deterministic_payload(64 * 1024);
    let total = payload.len();
    let started_order = Arc::new(Mutex::new(Vec::<String>::new()));
    let order_srv = Arc::clone(&started_order);

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    tokio::spawn(async move {
        let data = Arc::new(payload);
        while let Ok((mut socket, _)) = listener.accept().await {
            let data = Arc::clone(&data);
            let order_srv = Arc::clone(&order_srv);
            tokio::spawn(async move {
                let Some((method, path, headers)) = read_req_header(&mut socket).await else {
                    return;
                };
                if method == "HEAD" {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
                    );
                    let _ = socket.write_all(hdr.as_bytes()).await;
                    return;
                }
                {
                    let mut list = order_srv.lock().expect("order lock");
                    if !list.contains(&path) {
                        list.push(path.clone());
                    }
                }
                tokio::time::sleep(Duration::from_millis(40)).await;
                if let Some((start, end)) = parse_range_header(&headers, total) {
                    let slice = &data[start..=end];
                    let hdr = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{end}/{total}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        slice.len()
                    );
                    let _ = socket.write_all(hdr.as_bytes()).await;
                    let _ = socket.write_all(slice).await;
                } else {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
                    );
                    let _ = socket.write_all(hdr.as_bytes()).await;
                    let _ = socket.write_all(&data).await;
                }
            });
        }
    });

    let (dir, mut cfg) = temp_workspace("fifo_order");
    cfg.max_concurrent_downloads = 1;
    let engine = DownloadEngine::new(cfg).expect("init engine");

    let mut ids = Vec::new();
    for i in 1..=6 {
        let url = format!("http://{addr}/part{i:02}.rar");
        let mut req = DownloadRequest::new(url);
        req.max_connections = Some(1);
        let rec = engine
            .queue_download_lazy(
                req,
                Some(total as u64),
                true,
                vayulyn_core::DuplicatePolicy::Rename,
            )
            .await
            .expect("queue lazy");
        ids.push(rec.id);
    }

    for id in &ids {
        engine.start_background(id).expect("start fifo");
    }

    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        if engine.active_count().await == 0 {
            let list = engine.list_downloads().expect("list");
            if list.iter().all(|r| r.status == DownloadStatus::Completed) {
                break;
            }
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "FIFO test timed out"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let actual = started_order.lock().expect("order").clone();
    let expected: Vec<String> = (1..=6).map(|i| format!("/part{i:02}.rar")).collect();
    assert_eq!(actual, expected, "FIFO queue must NEVER skip parts!");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn e2e_separate_temp_dir_stages_part_and_finalizes_to_target_dir() {
    let payload = deterministic_payload(96 * 1024);
    let expected_sha = sha256_bytes_hex(&payload);
    let total = payload.len();

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let url = format!("http://{addr}/dual_dir.bin");

    tokio::spawn(async move {
        let data = Arc::new(payload);
        while let Ok((mut socket, _)) = listener.accept().await {
            let data = Arc::clone(&data);
            tokio::spawn(async move {
                let Some((method, _path, headers)) = read_req_header(&mut socket).await else {
                    return;
                };
                if method == "HEAD" {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
                    );
                    let _ = socket.write_all(hdr.as_bytes()).await;
                    return;
                }
                if let Some((start, end)) = parse_range_header(&headers, total) {
                    let slice = &data[start..=end];
                    let hdr = format!(
                        "HTTP/1.1 206 Partial Content\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{end}/{total}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        slice.len()
                    );
                    let _ = socket.write_all(hdr.as_bytes()).await;
                    let _ = socket.write_all(slice).await;
                } else {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
                    );
                    let _ = socket.write_all(hdr.as_bytes()).await;
                    let _ = socket.write_all(&data).await;
                }
            });
        }
    });

    let (dir, mut cfg) = temp_workspace("dual_dir");
    let temp_dir = dir.join("staging-temp");
    let final_dir = dir.join("final-output");
    cfg.temp_download_dir = Some(temp_dir.clone());
    cfg.default_download_dir = final_dir.clone();

    let engine = DownloadEngine::new(cfg).expect("init engine");
    let rec = engine
        .add_download(DownloadRequest::new(&url))
        .await
        .expect("add");
    assert!(
        rec.part_path.starts_with(&temp_dir),
        "expected part file in temp_dir ({:?}), got {:?}",
        temp_dir,
        rec.part_path
    );
    assert!(rec.final_path.starts_with(&final_dir));

    let done = engine.start_and_wait(&rec.id).await.expect("complete");
    assert_eq!(done.status, DownloadStatus::Completed);
    assert!(!done.part_path.exists());
    assert!(done.final_path.starts_with(&final_dir));
    assert_eq!(
        compute_file_checksum(&done.final_path, ChecksumAlgorithm::Sha256)
            .await
            .expect("sha"),
        expected_sha
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn e2e_pre_download_update_destination_preserves_bytes_and_moves_cleanly() {
    let payload = deterministic_payload(96 * 1024);
    let expected_sha = sha256_bytes_hex(&payload);
    let total = payload.len();

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let url = format!("http://{addr}/predl.bin");

    tokio::spawn(async move {
        let data = Arc::new(payload);
        while let Ok((mut socket, _)) = listener.accept().await {
            let data = Arc::clone(&data);
            tokio::spawn(async move {
                let Some((method, _path, headers)) = read_req_header(&mut socket).await else {
                    return;
                };
                if method == "HEAD" {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
                    );
                    let _ = socket.write_all(hdr.as_bytes()).await;
                    return;
                }
                if let Some((start, end)) = parse_range_header(&headers, total) {
                    let slice = &data[start..=end];
                    let hdr = format!(
                        "HTTP/1.1 206 Partial Content\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{end}/{total}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        slice.len()
                    );
                    let _ = socket.write_all(hdr.as_bytes()).await;
                    let _ = socket.write_all(slice).await;
                } else {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
                    );
                    let _ = socket.write_all(hdr.as_bytes()).await;
                    let _ = socket.write_all(&data).await;
                }
            });
        }
    });

    let (dir, cfg) = temp_workspace("predl_move");
    let engine = DownloadEngine::new(cfg).expect("init engine");
    let done = engine
        .download_now(DownloadRequest::new(&url))
        .await
        .expect("pre-download finished");

    let new_dir = dir.join("custom-folder");
    let moved = engine
        .update_destination(&done.id, new_dir.clone(), "renamed_ok.bin".to_string())
        .await
        .expect("move completed pre-download");
    assert_eq!(moved.final_path, new_dir.join("renamed_ok.bin"));
    assert!(moved.final_path.exists());
    assert_eq!(
        compute_file_checksum(&moved.final_path, ChecksumAlgorithm::Sha256)
            .await
            .expect("sha"),
        expected_sha
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn e2e_http1_segmented_smooth_speed_reporting_has_no_false_zero_drops() {
    let payload = deterministic_payload(512 * 1024);
    let expected_sha = sha256_bytes_hex(&payload);
    let total = payload.len();

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let url = format!("http://{addr}/smooth.bin");

    tokio::spawn(async move {
        let data = Arc::new(payload);
        while let Ok((mut socket, _)) = listener.accept().await {
            let data = Arc::clone(&data);
            tokio::spawn(async move {
                let Some((method, _path, headers)) = read_req_header(&mut socket).await else {
                    return;
                };
                if method == "HEAD" {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
                    );
                    let _ = socket.write_all(hdr.as_bytes()).await;
                    return;
                }
                let (start, end) = parse_range_header(&headers, total).unwrap_or((0, total - 1));
                let slice = &data[start..=end];
                let hdr = format!(
                    "HTTP/1.1 206 Partial Content\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{end}/{total}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    slice.len()
                );
                let _ = socket.write_all(hdr.as_bytes()).await;
                for chunk in slice.chunks(32 * 1024) {
                    if socket.write_all(chunk).await.is_err() {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(90)).await;
                }
            });
        }
    });

    let (dir, mut cfg) = temp_workspace("smooth_speed");
    cfg.prefer_http1_for_segments = true;
    let engine = DownloadEngine::new(cfg).expect("init engine");
    let mut rx = engine.subscribe();

    let mut req = DownloadRequest::new(&url);
    req.max_connections = Some(4);
    let rec = engine.add_download(req).await.expect("add");
    let handle = tokio::spawn({
        let eng = engine.clone();
        let id = rec.id.clone();
        async move { eng.start_and_wait(&id).await }
    });

    let mut speed_samples = Vec::new();
    while !handle.is_finished() {
        if let Ok(Ok(vayulyn_core::DownloadEvent::Progress(p))) =
            tokio::time::timeout(Duration::from_millis(100), rx.recv()).await
        {
            speed_samples.push(p.speed_bps);
        }
    }

    let done = handle.await.expect("join").expect("complete");
    assert_eq!(done.status, DownloadStatus::Completed);
    assert!(!speed_samples.is_empty(), "must emit live progress samples");
    assert!(
        speed_samples.iter().all(|&s| s > 0),
        "rolling speed smoother must avoid false 0 B/s drops during active transfer: {speed_samples:?}"
    );
    assert_eq!(
        compute_file_checksum(&done.final_path, ChecksumAlgorithm::Sha256)
            .await
            .expect("sha"),
        expected_sha
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn e2e_redownload_resets_and_recompletes_cleanly() {
    let payload = deterministic_payload(64 * 1024);
    let expected_sha = sha256_bytes_hex(&payload);
    let total = payload.len();

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let url = format!("http://{addr}/redl.bin");

    tokio::spawn(async move {
        let data = Arc::new(payload);
        while let Ok((mut socket, _)) = listener.accept().await {
            let data = Arc::clone(&data);
            tokio::spawn(async move {
                let Some((method, _path, _headers)) = read_req_header(&mut socket).await else {
                    return;
                };
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
                );
                let _ = socket.write_all(hdr.as_bytes()).await;
                if method != "HEAD" {
                    let _ = socket.write_all(&data).await;
                }
            });
        }
    });

    let (dir, cfg) = temp_workspace("redownload");
    let engine = DownloadEngine::new(cfg).expect("init engine");
    let done = engine
        .download_now(DownloadRequest::new(&url))
        .await
        .expect("initial download");
    assert_eq!(done.status, DownloadStatus::Completed);

    let _ = engine.redownload(&done.id).await.expect("redownload");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(rec) = engine.get_download(&done.id).expect("get") {
            if rec.status == DownloadStatus::Completed && rec.final_path.exists() {
                assert_eq!(
                    compute_file_checksum(&rec.final_path, ChecksumAlgorithm::Sha256)
                        .await
                        .expect("sha"),
                    expected_sha
                );
                break;
            }
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "redownload timed out"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let _ = std::fs::remove_dir_all(&dir);
}
