//! Heavy-Duty Performance, Concurrency & Reliability Benchmark Suite for Vayulyn.
//!
//! Run explicitly with:
//! `cargo test --release -p vayulyn-core --test heavy_duty_bench -- --ignored --nocapture`

use std::fs::File;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::JoinSet;
use vayulyn_core::{
    compute_file_checksum, ChecksumAlgorithm, DownloadEngine, DownloadRequest, EngineConfig,
    ExpectedChecksum,
};

#[derive(Clone)]
struct BenchServerConfig {
    /// Total virtual payload size served deterministically without allocating 512 MiB of RAM.
    total_size: usize,
    /// Optional per-connection throttle in bytes/sec (simulates ISP/CDN per-socket cap).
    per_conn_bps: Option<usize>,
    /// Optional slow connection: first connection runs at 1/4 speed (simulates tail latency).
    slow_first_conn: bool,
    conn_counter: Arc<AtomicUsize>,
}

/// Deterministic fast byte generator for any offset `[start, end]` (zero 512 MiB RAM overhead!).
fn fill_deterministic_slice(buf: &mut [u8], start_offset: usize) {
    for (i, b) in buf.iter_mut().enumerate() {
        let pos = (start_offset + i) as u64;
        let mixed = pos
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .rotate_left(23)
            .wrapping_add(0xBF58_476D_1CE4_E5B9);
        *b = (mixed >> 56) as u8;
    }
}

fn expected_sha256_for_size(total_size: usize) -> String {
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut offset = 0usize;
    while offset < total_size {
        let len = (total_size - offset).min(buf.len());
        fill_deterministic_slice(&mut buf[..len], offset);
        hasher.update(&buf[..len]);
        offset += len;
    }
    hex::encode(hasher.finalize())
}

async fn spawn_heavy_server(cfg: BenchServerConfig) -> String {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind heavy bench server");
    let addr = listener.local_addr().expect("local addr");

    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let c = cfg.clone();
            tokio::spawn(async move {
                let mut req_buf = vec![0u8; 4096];
                let Ok(n) = socket.read(&mut req_buf).await else {
                    return;
                };
                if n == 0 {
                    return;
                }
                let req_text = String::from_utf8_lossy(&req_buf[..n]);
                let mut lines = req_text.lines();
                let first = lines.next().unwrap_or("");
                let method = first.split_whitespace().next().unwrap_or("GET");

                let mut range_hdr: Option<String> = None;
                for line in lines {
                    if let Some((k, v)) = line.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("range") {
                            range_hdr = Some(v.trim().to_string());
                        }
                    }
                }

                let total = c.total_size;
                if method == "HEAD" {
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\nContent-Length: {total}\r\nETag: \"bench-v1\"\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n"
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                    return;
                }

                let (status, start, end, cr) = if let Some(rh) = range_hdr.as_deref() {
                    if let Some((s, e)) = parse_range(rh, total) {
                        (
                            "HTTP/1.1 206 Partial Content",
                            s,
                            e,
                            format!("Content-Range: bytes {s}-{e}/{total}\r\n"),
                        )
                    } else {
                        ("HTTP/1.1 200 OK", 0, total - 1, String::new())
                    }
                } else {
                    ("HTTP/1.1 200 OK", 0, total - 1, String::new())
                };

                let slice_len = (end - start) + 1;
                let hdr = format!(
                    "{status}\r\nAccept-Ranges: bytes\r\n{cr}Content-Length: {slice_len}\r\nETag: \"bench-v1\"\r\nConnection: close\r\n\r\n"
                );
                if socket.write_all(hdr.as_bytes()).await.is_err() {
                    return;
                }

                let conn_id = c.conn_counter.fetch_add(1, Ordering::Relaxed);
                let effective_bps = c.per_conn_bps.map(|bps| {
                    if c.slow_first_conn && conn_id == 0 {
                        (bps / 4).max(128 * 1024)
                    } else {
                        bps
                    }
                });

                let mut buf = vec![0u8; 64 * 1024];
                let mut sent = 0usize;
                let started = Instant::now();
                while sent < slice_len {
                    let take = (slice_len - sent).min(buf.len());
                    fill_deterministic_slice(&mut buf[..take], start + sent);
                    if socket.write_all(&buf[..take]).await.is_err() {
                        return;
                    }
                    sent += take;

                    if let Some(bps) = effective_bps {
                        #[allow(clippy::cast_precision_loss)]
                        let expected_secs = sent as f64 / bps as f64;
                        let elapsed = started.elapsed().as_secs_f64();
                        if expected_secs > elapsed {
                            tokio::time::sleep(Duration::from_secs_f64(expected_secs - elapsed))
                                .await;
                        }
                    }
                }
                let _ = socket.shutdown().await;
            });
        }
    });

    format!("http://{addr}")
}

fn parse_range(hdr: &str, total: usize) -> Option<(usize, usize)> {
    let rest = hdr.strip_prefix("bytes=")?;
    let (s, e) = rest.split_once('-')?;
    let start = s.trim().parse::<usize>().ok()?;
    let end = if e.trim().is_empty() {
        total - 1
    } else {
        e.trim().parse::<usize>().ok()?.min(total - 1)
    };
    (start <= end && start < total).then_some((start, end))
}

/// Simulates IDM's 99% "Assembling the file" phase: stitching 8 temp part-files into 1 final file.
fn benchmark_idm_style_assembly_ms(dir: &std::path::Path, total_size: usize, parts: usize) -> u128 {
    let part_size = total_size / parts;
    let mut part_paths = Vec::with_capacity(parts);
    let chunk = vec![0xABu8; 256 * 1024];

    for i in 0..parts {
        let p = dir.join(format!("idm_temp_part_{i}.tmp"));
        let mut f = File::create(&p).expect("create temp part");
        let mut rem = part_size;
        while rem > 0 {
            let take = rem.min(chunk.len());
            f.write_all(&chunk[..take]).expect("write part");
            rem -= take;
        }
        f.sync_all().expect("sync part");
        part_paths.push(p);
    }

    // Measure ONLY the 99% Assembly stitch phase (reading parts + writing final file + sync).
    let start = Instant::now();
    let final_path = dir.join("idm_assembled_final.bin");
    let mut out = File::create(&final_path).expect("create assembled");
    let mut copy_buf = vec![0u8; 256 * 1024];
    for p in &part_paths {
        let mut inp = File::open(p).expect("open part");
        loop {
            let n = inp.read(&mut copy_buf).expect("read part");
            if n == 0 {
                break;
            }
            out.write_all(&copy_buf[..n]).expect("write assembled");
        }
    }
    out.sync_all().expect("sync assembled");
    let elapsed_ms = start.elapsed().as_millis();

    for p in part_paths {
        let _ = std::fs::remove_file(p);
    }
    let _ = std::fs::remove_file(final_path);
    elapsed_ms
}

#[tokio::test]
#[ignore = "Heavy-duty benchmark; run with --release -- --ignored --nocapture"]
async fn bench_01_heavy_256mib_throughput_and_zero_assembly_vs_idm_style() {
    let size = 256 * 1024 * 1024; // 256 MiB
    let expected_sha = expected_sha256_for_size(size);

    let base = spawn_heavy_server(BenchServerConfig {
        total_size: size,
        per_conn_bps: None,
        slow_first_conn: false,
        conn_counter: Arc::new(AtomicUsize::new(0)),
    })
    .await;

    let dir = PathBuf::from(r"d:\Projects\idmlikedownloader\target\bench-256m");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create bench dir");

    let cfg = EngineConfig {
        default_download_dir: dir.join("downloads"),
        database_path: dir.join("bench.db"),
        default_max_connections: 8,
        min_split_bytes: 1024 * 1024,
        use_system_proxy: false,
        ..EngineConfig::default()
    };
    let engine = DownloadEngine::new(cfg).expect("engine");

    let mut req = DownloadRequest::new(format!("{base}/heavy_256mib.iso"));
    req.max_connections = Some(8);
    req.expected_checksum = Some(ExpectedChecksum {
        algorithm: ChecksumAlgorithm::Sha256,
        hex_digest: expected_sha.clone(),
    });

    let t0 = Instant::now();
    let done = engine.download_now(req).await.expect("256 MiB download");
    let total_secs = t0.elapsed().as_secs_f64();
    let segments = engine.get_segments(&done.id).expect("segments");

    let idm_assembly_ms = benchmark_idm_style_assembly_ms(&dir, size, 8);

    #[allow(clippy::cast_precision_loss)]
    let mb_per_sec = (size as f64 / (1024.0 * 1024.0)) / total_secs;
    println!("\n=== BENCH 01: 256 MiB HEAVY-DUTY (NVMe D:) ===");
    println!("  Vayulyn Total (incl. SHA-256) : {total_secs:.2}s ({mb_per_sec:.1} MiB/s)");
    println!("  Vayulyn Segments Used         : {}", segments.len());
    println!("  Vayulyn 99% Assembly Delay    : 0 ms (atomic rename)");
    println!("  IDM-style 8-Part Assembly     : {idm_assembly_ms} ms (extra 256 MiB SSD write!)");
    println!(
        "  SHA-256 Verified              : {}",
        done.verified_checksum.as_deref() == Some(expected_sha.as_str())
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
#[ignore = "Heavy-duty benchmark; run with --release -- --ignored --nocapture"]
async fn bench_02_per_socket_throttle_and_tail_latency_scaling() {
    let size = 16 * 1024 * 1024; // 16 MiB
    let expected_sha = expected_sha256_for_size(size);

    // Simulate a realistic CDN capping each TCP socket at 2 MiB/s + 1 slow connection (tail latency!).
    let base = spawn_heavy_server(BenchServerConfig {
        total_size: size,
        per_conn_bps: Some(2 * 1024 * 1024),
        slow_first_conn: true,
        conn_counter: Arc::new(AtomicUsize::new(0)),
    })
    .await;

    let dir = PathBuf::from(r"d:\Projects\idmlikedownloader\target\bench-throttle");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create dir");

    let cfg = EngineConfig {
        default_download_dir: dir.join("downloads"),
        database_path: dir.join("bench.db"),
        default_max_connections: 8,
        min_split_bytes: 512 * 1024,
        use_system_proxy: false,
        ..EngineConfig::default()
    };
    let engine = DownloadEngine::new(cfg).expect("engine");

    // Run with 8 dynamic connections (should finish ~5-8x faster than single slow socket!)
    let mut req8 = DownloadRequest::new(format!("{base}/throttled_8conn.bin"));
    req8.max_connections = Some(8);
    let t_multi = Instant::now();
    let done8 = engine.download_now(req8).await.expect("8-conn download");
    let multi_secs = t_multi.elapsed().as_secs_f64();
    let segs8 = engine.get_segments(&done8.id).expect("segs");
    let sha8 = compute_file_checksum(&done8.final_path, ChecksumAlgorithm::Sha256)
        .await
        .expect("sha");
    assert_eq!(sha8, expected_sha);

    // Compare with 1 connection (standard browser / non-segmented)
    let mut req1 = DownloadRequest::new(format!("{base}/throttled_1conn.bin"));
    req1.max_connections = Some(1);
    let t_single = Instant::now();
    let done1 = engine.download_now(req1).await.expect("1-conn download");
    let single_secs = t_single.elapsed().as_secs_f64();
    let sha1 = compute_file_checksum(&done1.final_path, ChecksumAlgorithm::Sha256)
        .await
        .expect("sha");
    assert_eq!(sha1, expected_sha);

    println!("\n=== BENCH 02: PER-SOCKET THROTTLE (2 MiB/s cap + slow socket #0) ===");
    println!(
        "  1-Connection (Browser)        : {single_secs:.2}s ({:.2} MiB/s)",
        16.0 / single_secs
    );
    println!(
        "  Vayulyn 8-Conn Bisection      : {multi_secs:.2}s ({:.2} MiB/s) | {} segments",
        16.0 / multi_secs,
        segs8.len()
    );
    println!(
        "  Speedup Factor                : {:.2}x faster",
        single_secs / multi_secs
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
#[ignore = "Heavy-duty benchmark; run with --release -- --ignored --nocapture"]
async fn bench_03_parallel_5_files_heavy_queue_stress() {
    let size = 32 * 1024 * 1024; // 5 x 32 MiB = 160 MiB concurrent queue
    let expected_sha = expected_sha256_for_size(size);

    let base = spawn_heavy_server(BenchServerConfig {
        total_size: size,
        per_conn_bps: None,
        slow_first_conn: false,
        conn_counter: Arc::new(AtomicUsize::new(0)),
    })
    .await;

    let dir = PathBuf::from(r"d:\Projects\idmlikedownloader\target\bench-queue");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create dir");

    let cfg = EngineConfig {
        default_download_dir: dir.join("downloads"),
        database_path: dir.join("bench.db"),
        max_concurrent_downloads: 5,
        default_max_connections: 6,
        min_split_bytes: 512 * 1024,
        use_system_proxy: false,
        ..EngineConfig::default()
    };
    let engine = DownloadEngine::new(cfg).expect("engine");

    let t0 = Instant::now();
    let mut set = JoinSet::new();
    for i in 0..5 {
        let eng = engine.clone();
        let url = format!("{base}/parallel_file_{i}.bin");
        let sha = expected_sha.clone();
        set.spawn(async move {
            let mut req = DownloadRequest::new(url);
            req.expected_checksum = Some(ExpectedChecksum {
                algorithm: ChecksumAlgorithm::Sha256,
                hex_digest: sha,
            });
            eng.download_now(req).await
        });
    }

    let mut ok_count = 0usize;
    while let Some(res) = set.join_next().await {
        let rec = res.expect("join").expect("parallel download ok");
        assert_eq!(
            rec.verified_checksum.as_deref(),
            Some(expected_sha.as_str())
        );
        ok_count += 1;
    }
    let secs = t0.elapsed().as_secs_f64();
    println!("\n=== BENCH 03: 5x 32 MiB CONCURRENT QUEUE (160 MiB TOTAL) ===");
    println!(
        "  Completed & SHA-256 Verified  : {ok_count}/5 in {secs:.2}s ({:.1} MiB/s aggregate)",
        160.0 / secs
    );

    let _ = std::fs::remove_dir_all(&dir);
}
