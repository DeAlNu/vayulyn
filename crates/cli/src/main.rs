//! Production CLI for Vayulyn (`vayulyn`).

use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;

use clap::{Parser, Subcommand};
use vayulyn_core::{
    compute_file_checksum, ChecksumAlgorithm, DownloadEngine, DownloadEvent, DownloadRequest,
    EngineConfig, ExpectedChecksum, VayulynError,
};

#[derive(Debug, Parser)]
#[command(
    name = "vayulyn",
    version,
    about = "Vayulyn — Swift as wind, seamless as water. Memory-safe segmented download manager."
)]
struct Cli {
    /// Custom SQLite WAL database path (defaults to ./vayulyn.db).
    #[arg(long, global = true, default_value = "vayulyn.db")]
    db: PathBuf,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Inspect remote URL metadata (size, filename, range support, `ETag`) without downloading.
    Probe {
        /// Target HTTP/HTTPS URL.
        url: String,
        /// Extra HTTP header in "Name: Value" format (repeatable).
        #[arg(short = 'H', long = "header")]
        headers: Vec<String>,
    },
    /// Download a file with Dynamic Bisection and Zero-Assembly disk I/O.
    Download {
        /// Target HTTP/HTTPS URL.
        url: String,
        /// Output directory (defaults to current directory).
        #[arg(short = 'o', long = "out-dir", default_value = ".")]
        out_dir: PathBuf,
        /// Explicit output filename (automatically sanitized).
        #[arg(short = 'n', long = "name")]
        filename: Option<String>,
        /// Maximum parallel connections (default: 8).
        #[arg(short = 'c', long = "connections", default_value_t = 8)]
        connections: usize,
        /// Optional speed limit in KiB/s.
        #[arg(long = "limit-kbps")]
        limit_kbps: Option<u64>,
        /// Optional expected SHA-256 hex digest to verify upon completion.
        #[arg(long)]
        sha256: Option<String>,
        /// Optional expected BLAKE3 hex digest to verify upon completion.
        #[arg(long)]
        blake3: Option<String>,
        /// Extra HTTP header in "Name: Value" format (repeatable).
        #[arg(short = 'H', long = "header")]
        headers: Vec<String>,
    },
    /// Resume a paused or interrupted download by ID.
    Resume {
        /// Download ID (or prefix) from `vayulyn list`.
        id: String,
    },
    /// List persisted downloads from the SQLite WAL store.
    List,
    /// Download an HLS (`.m3u8`) adaptive stream with parallel segment fetching.
    Hls {
        /// Master or Media `.m3u8` playlist URL.
        url: String,
        /// Output directory (defaults to current directory).
        #[arg(short = 'o', long = "out-dir", default_value = ".")]
        out_dir: PathBuf,
        /// Output filename (e.g., `video.ts`).
        #[arg(short = 'n', long = "name", default_value = "stream.ts")]
        filename: String,
        /// Maximum parallel segment fetches (default: 6).
        #[arg(short = 'c', long = "connections", default_value_t = 6)]
        connections: usize,
        /// Extra HTTP header in "Name: Value" format (repeatable).
        #[arg(short = 'H', long = "header")]
        headers: Vec<String>,
    },
    /// Download a file across multiple candidate mirror URLs with automatic failover.
    Mirror {
        /// Two or more mirror URLs pointing to the same file.
        #[arg(required = true)]
        urls: Vec<String>,
        /// Output directory (defaults to current directory).
        #[arg(short = 'o', long = "out-dir", default_value = ".")]
        out_dir: PathBuf,
        /// Maximum parallel connections (default: 8).
        #[arg(short = 'c', long = "connections", default_value_t = 8)]
        connections: usize,
    },
    /// Compute or verify a local file's cryptographic checksum.
    Verify {
        /// Path to the local file.
        file: PathBuf,
        /// Checksum algorithm: sha256 or blake3.
        #[arg(long, default_value = "sha256")]
        algo: String,
        /// Optional expected hex digest to compare against.
        #[arg(long)]
        expected: Option<String>,
    },
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    if let Err(err) = run(cli).await {
        eprintln!("Error: {err}");
        std::process::exit(1);
    }
}

#[allow(clippy::too_many_lines)]
async fn run(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    let config = EngineConfig {
        database_path: cli.db,
        ..EngineConfig::default()
    };
    let engine = DownloadEngine::new(config)?;

    match cli.command {
        Commands::Probe { url, headers } => {
            let header_map = parse_headers(&headers);
            let meta = engine.probe(&url, &header_map).await?;
            println!("Final URL      : {}", meta.final_url);
            println!("Filename       : {}", meta.filename);
            println!(
                "Content-Length : {}",
                meta.content_length
                    .map_or_else(|| "Unknown".to_string(), format_bytes)
            );
            println!(
                "Accept-Ranges  : {}",
                if meta.supports_range {
                    "Yes (multi-segment)"
                } else {
                    "No (single-stream)"
                }
            );
            if let Some(ct) = meta.content_type {
                println!("Content-Type   : {ct}");
            }
            if let Some(etag) = meta.etag {
                println!("ETag           : {etag}");
            }
        }
        Commands::Download {
            url,
            out_dir,
            filename,
            connections,
            limit_kbps,
            sha256,
            blake3,
            headers,
        } => {
            let expected_checksum = match (sha256, blake3) {
                (Some(hex_digest), _) => Some(ExpectedChecksum {
                    algorithm: ChecksumAlgorithm::Sha256,
                    hex_digest,
                }),
                (None, Some(hex_digest)) => Some(ExpectedChecksum {
                    algorithm: ChecksumAlgorithm::Blake3,
                    hex_digest,
                }),
                (None, None) => None,
            };

            let req = DownloadRequest {
                url,
                save_dir: Some(out_dir),
                filename,
                referrer_page_url: None,
                headers: parse_headers(&headers),
                max_connections: Some(connections.max(1)),
                speed_limit_bps: limit_kbps.map(|k| k.saturating_mul(1024)),
                expected_checksum,
            };

            let rec = engine.add_download(req).await?;
            println!(
                "Queued [{}] -> {} ({})",
                &rec.id[..8],
                rec.filename,
                rec.total_size
                    .map_or_else(|| "unknown size".to_string(), format_bytes)
            );
            run_with_progress(&engine, &rec.id).await?;
        }
        Commands::Resume { id } => {
            let matches: Vec<_> = engine
                .list_downloads()?
                .into_iter()
                .filter(|d| d.id.starts_with(&id))
                .collect();
            let target = matches
                .first()
                .ok_or_else(|| VayulynError::NotFound(id.clone()))?;
            println!("Resuming [{}] -> {}", &target.id[..8], target.filename);
            run_with_progress(&engine, &target.id).await?;
        }
        Commands::List => {
            let downloads = engine.list_downloads()?;
            if downloads.is_empty() {
                println!("No downloads recorded yet.");
                return Ok(());
            }
            println!("{:<10} {:<13} {:<18} FILENAME", "ID", "STATUS", "PROGRESS");
            for d in downloads {
                let progress = match d.total_size {
                    Some(total) if total > 0 => {
                        let pct = d.downloaded_bytes.saturating_mul(100) / total;
                        format!("{pct}% ({})", format_bytes(total))
                    }
                    _ => format_bytes(d.downloaded_bytes),
                };
                println!(
                    "{:<10} {:<13} {:<18} {}",
                    &d.id[..8],
                    d.status.as_str(),
                    progress,
                    d.filename
                );
            }
        }
        Commands::Hls {
            url,
            out_dir,
            filename,
            connections,
            headers,
        } => {
            let client = reqwest::Client::builder()
                .user_agent(format!("Vayulyn/{}", env!("CARGO_PKG_VERSION")))
                .build()?;
            let header_map = parse_headers(&headers);
            println!("Fetching HLS stream -> {filename} ({connections} parallel workers)...");
            let saved = vayulyn_core::hls::download_hls_stream(
                &client,
                &url,
                &header_map,
                &out_dir,
                &filename,
                connections,
            )
            .await?;
            let final_media =
                vayulyn_core::hooks::remux_ts_to_mp4_if_available(saved, None).await?;
            println!("Completed HLS stream: {}", final_media.display());
        }
        Commands::Mirror {
            urls,
            out_dir,
            connections,
        } => {
            let mut req = DownloadRequest::new(urls.first().cloned().unwrap_or_default());
            req.save_dir = Some(out_dir);
            req.max_connections = Some(connections.max(1));
            println!("Ranking {} candidate mirrors...", urls.len());
            let done = vayulyn_core::mirror::download_with_mirrors(&engine, &urls, req).await?;
            println!("Completed via mirror: {}", done.final_path.display());
        }
        Commands::Verify {
            file,
            algo,
            expected,
        } => {
            let algorithm = if algo.eq_ignore_ascii_case("blake3") {
                ChecksumAlgorithm::Blake3
            } else {
                ChecksumAlgorithm::Sha256
            };
            let digest = compute_file_checksum(&file, algorithm).await?;
            println!("{algorithm}: {digest}");
            if let Some(exp) = expected {
                if digest.eq_ignore_ascii_case(exp.trim()) {
                    println!("Integrity: MATCH");
                } else {
                    eprintln!("Integrity: MISMATCH (expected {})", exp.trim());
                    std::process::exit(2);
                }
            }
        }
    }

    Ok(())
}

async fn run_with_progress(
    engine: &DownloadEngine,
    download_id: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut rx = engine.subscribe();
    let target_id = download_id.to_string();

    let printer = tokio::spawn(async move {
        while let Ok(evt) = rx.recv().await {
            if let DownloadEvent::Progress(p) = evt {
                if p.download_id == target_id {
                    let pct = p
                        .total_size
                        .filter(|&t| t > 0)
                        .map_or(0, |t| p.downloaded_bytes.saturating_mul(100) / t);
                    let eta = p
                        .eta_secs
                        .map_or_else(|| "--".to_string(), |s| format!("{s}s"));
                    print!(
                        "\r  {pct:3}% | {} / {} | {}/s | {} conns | ETA {eta}   ",
                        format_bytes(p.downloaded_bytes),
                        p.total_size.map_or_else(|| "?".to_string(), format_bytes),
                        format_bytes(p.speed_bps),
                        p.active_connections
                    );
                    let _ = std::io::stdout().flush();
                }
            }
        }
    });

    let engine_ctrl = engine.clone();
    let id_ctrl = download_id.to_string();
    let ctrl_c = tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            let _ = engine_ctrl.pause(&id_ctrl).await;
        }
    });

    let result = engine.start_and_wait(download_id).await;
    printer.abort();
    ctrl_c.abort();
    println!();

    match result {
        Ok(done) => {
            println!("Completed: {}", done.final_path.display());
            if let Some(hash) = done.verified_checksum {
                println!("Verified : {hash}");
            }
            Ok(())
        }
        Err(VayulynError::Paused) => {
            println!(
                "Paused safely. Resume anytime with: vayulyn resume {}",
                &download_id[..8]
            );
            Ok(())
        }
        Err(err) => Err(Box::new(err)),
    }
}

fn parse_headers(raw: &[String]) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for item in raw {
        if let Some((k, v)) = item.split_once(':') {
            map.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    map
}

fn format_bytes(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * 1024;
    const GIB: u64 = 1024 * 1024 * 1024;

    if bytes >= GIB {
        let whole = bytes / GIB;
        let dec = ((bytes % GIB) * 100) / GIB;
        format!("{whole}.{dec:02} GiB")
    } else if bytes >= MIB {
        let whole = bytes / MIB;
        let dec = ((bytes % MIB) * 100) / MIB;
        format!("{whole}.{dec:02} MiB")
    } else if bytes >= KIB {
        let whole = bytes / KIB;
        let dec = ((bytes % KIB) * 10) / KIB;
        format!("{whole}.{dec} KiB")
    } else {
        format!("{bytes} B")
    }
}
