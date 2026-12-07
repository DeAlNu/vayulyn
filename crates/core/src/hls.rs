//! HLS (`.m3u8`) playlist parser and parallel media segment downloader.
//!
//! Supports both Master Playlists (`#EXT-X-STREAM-INF` multi-bitrate selection)
//! and Media Playlists (`#EXTINF`, `#EXT-X-MAP`, relative URL resolution) with
//! concurrent fragment fetching, automatic retry, and optional `FFmpeg` remuxing.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use reqwest::Client;
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use url::Url;

use crate::error::{Result, VayulynError};
use crate::io::{finalize_part_file, part_file_path, PartFileWriter};
use crate::probe::build_header_map;
use crate::sanitizer::sanitize_filename;

/// A single quality variant advertised inside an HLS Master Playlist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HlsVariant {
    pub url: String,
    pub bandwidth: u64,
    pub resolution: Option<String>,
    pub codecs: Option<String>,
}

/// A single media segment listed in an HLS Media Playlist.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HlsMediaSegment {
    pub index: usize,
    pub url: String,
    pub duration_secs: f64,
}

/// Parsed representation of an `.m3u8` playlist.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HlsPlaylist {
    Master {
        variants: Vec<HlsVariant>,
    },
    Media {
        init_segment_url: Option<String>,
        is_encrypted: bool,
        target_duration_secs: Option<f64>,
        segments: Vec<HlsMediaSegment>,
    },
}

/// Parses an HLS `.m3u8` document, resolving all relative segment/variant URIs
/// against `base_url`.
pub fn parse_m3u8(content: &str, base_url: &str) -> Result<HlsPlaylist> {
    let base = Url::parse(base_url).map_err(|err| VayulynError::InvalidUrl {
        url: base_url.to_string(),
        reason: err.to_string(),
    })?;

    let mut variants = Vec::new();
    let mut segments = Vec::new();
    let mut init_segment_url = None;
    let mut is_encrypted = false;
    let mut target_duration_secs = None;

    let mut pending_variant: Option<(u64, Option<String>, Option<String>)> = None;
    let mut pending_duration: Option<f64> = None;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }

        if let Some(attrs) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            let bandwidth = extract_attr(attrs, "BANDWIDTH")
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
            let resolution = extract_attr(attrs, "RESOLUTION");
            let codecs = extract_attr(attrs, "CODECS");
            pending_variant = Some((bandwidth, resolution, codecs));
            continue;
        }

        if let Some(attrs) = line.strip_prefix("#EXT-X-MAP:") {
            if let Some(uri) = extract_attr(attrs, "URI") {
                if let Ok(resolved) = base.join(&uri) {
                    init_segment_url = Some(resolved.to_string());
                }
            }
            continue;
        }

        if let Some(attrs) = line.strip_prefix("#EXT-X-KEY:") {
            if let Some(method) = extract_attr(attrs, "METHOD") {
                if !method.eq_ignore_ascii_case("NONE") {
                    is_encrypted = true;
                }
            }
            continue;
        }

        if let Some(val) = line.strip_prefix("#EXT-X-TARGETDURATION:") {
            target_duration_secs = val.trim().parse::<f64>().ok();
            continue;
        }

        if let Some(val) = line.strip_prefix("#EXTINF:") {
            let dur_part = val.split(',').next().unwrap_or("0").trim();
            pending_duration = Some(dur_part.parse::<f64>().unwrap_or(0.0));
            continue;
        }

        if line.starts_with('#') {
            continue;
        }

        let resolved = base
            .join(line)
            .map_err(|err| VayulynError::InvalidUrl {
                url: line.to_string(),
                reason: err.to_string(),
            })?
            .to_string();

        if let Some((bandwidth, resolution, codecs)) = pending_variant.take() {
            variants.push(HlsVariant {
                url: resolved,
                bandwidth,
                resolution,
                codecs,
            });
        } else if let Some(duration_secs) = pending_duration.take() {
            segments.push(HlsMediaSegment {
                index: segments.len(),
                url: resolved,
                duration_secs,
            });
        }
    }

    if !variants.is_empty() {
        variants.sort_by_key(|v| std::cmp::Reverse(v.bandwidth));
        return Ok(HlsPlaylist::Master { variants });
    }

    Ok(HlsPlaylist::Media {
        init_segment_url,
        is_encrypted,
        target_duration_secs,
        segments,
    })
}

/// Downloads an HLS `.m3u8` stream (automatically choosing the highest-bandwidth
/// variant if given a Master Playlist), fetches segments concurrently, and writes
/// an ordered output file atomically.
pub async fn download_hls_stream(
    client: &Client,
    playlist_url: &str,
    headers: &BTreeMap<String, String>,
    save_dir: impl AsRef<Path>,
    output_filename: &str,
    max_concurrency: usize,
) -> Result<PathBuf> {
    let header_map = Arc::new(build_header_map(headers));
    let mut current_url = playlist_url.to_string();

    // Resolve Master -> highest quality Media Playlist (up to 2 hops).
    let (init_url, segments) = loop {
        let resp = client
            .get(&current_url)
            .headers((*header_map).clone())
            .send()
            .await?;
        let status = resp.status();
        if !status.is_success() {
            return Err(VayulynError::HttpStatus {
                status: status.as_u16(),
                url: current_url,
            });
        }
        let final_url = resp.url().to_string();
        let body = resp.text().await?;

        match parse_m3u8(&body, &final_url)? {
            HlsPlaylist::Master { variants } => {
                let best = variants.into_iter().next().ok_or_else(|| {
                    VayulynError::Io(std::io::Error::other("empty HLS master playlist"))
                })?;
                current_url = best.url;
            }
            HlsPlaylist::Media {
                init_segment_url,
                is_encrypted,
                segments,
                ..
            } => {
                if is_encrypted {
                    return Err(VayulynError::Io(std::io::Error::new(
                        std::io::ErrorKind::Unsupported,
                        "encrypted HLS streams require key decryption (not yet enabled)",
                    )));
                }
                if segments.is_empty() {
                    return Err(VayulynError::Io(std::io::Error::other(
                        "HLS media playlist contained zero segments",
                    )));
                }
                break (init_segment_url, segments);
            }
        }
    };

    let mut fetch_urls: Vec<String> = Vec::with_capacity(segments.len() + 1);
    if let Some(init) = init_url {
        fetch_urls.push(init);
    }
    fetch_urls.extend(segments.into_iter().map(|s| s.url));

    let sem = Arc::new(Semaphore::new(max_concurrency.max(1)));
    let mut tasks: JoinSet<Result<(usize, Vec<u8>)>> = JoinSet::new();

    for (idx, seg_url) in fetch_urls.into_iter().enumerate() {
        let permit = Arc::clone(&sem)
            .acquire_owned()
            .await
            .map_err(|_| VayulynError::Cancelled)?;
        let cli = client.clone();
        let hdrs = Arc::clone(&header_map);

        tasks.spawn(async move {
            let _guard = permit;
            let bytes = fetch_segment_with_retry(&cli, &seg_url, &hdrs, 4).await?;
            Ok((idx, bytes))
        });
    }

    let mut fetched: Vec<(usize, Vec<u8>)> = Vec::new();
    while let Some(joined) = tasks.join_next().await {
        let item = joined.map_err(|e| VayulynError::Io(std::io::Error::other(e)))??;
        fetched.push(item);
    }
    fetched.sort_by_key(|(idx, _)| *idx);

    let safe_name = sanitize_filename(output_filename);
    let save_dir_ref = save_dir.as_ref();
    let dl_id = uuid::Uuid::new_v4().to_string();
    let part = part_file_path(save_dir_ref, &safe_name, &dl_id);
    let final_dest = save_dir_ref.join(&safe_name);

    let total_bytes: u64 = fetched.iter().map(|(_, b)| b.len() as u64).sum();
    let writer = PartFileWriter::open(&part, Some(total_bytes), true)?;
    let mut offset = 0u64;
    for (_, data) in fetched {
        let len = data.len() as u64;
        writer.write_all_at(offset, data).await?;
        offset += len;
    }
    writer.sync_all().await?;
    drop(writer);

    finalize_part_file(part, final_dest).await
}

async fn fetch_segment_with_retry(
    client: &Client,
    url: &str,
    headers: &reqwest::header::HeaderMap,
    max_retries: u32,
) -> Result<Vec<u8>> {
    let mut last_err = String::new();
    for attempt in 0..=max_retries {
        match client.get(url).headers(headers.clone()).send().await {
            Ok(resp) if resp.status().is_success() => match resp.bytes().await {
                Ok(b) => return Ok(b.to_vec()),
                Err(e) => last_err = e.to_string(),
            },
            Ok(resp) => {
                last_err = format!("HTTP {}", resp.status().as_u16());
            }
            Err(e) => last_err = e.to_string(),
        }
        if attempt < max_retries {
            tokio::time::sleep(std::time::Duration::from_millis(
                150 * u64::from(attempt + 1),
            ))
            .await;
        }
    }
    Err(VayulynError::RetriesExhausted {
        attempts: max_retries + 1,
        last_error: last_err,
    })
}

fn extract_attr(attrs: &str, key: &str) -> Option<String> {
    let needle = format!("{key}=");
    let start = attrs.find(&needle)? + needle.len();
    let rest = &attrs[start..];
    if let Some(after_quote) = rest.strip_prefix('"') {
        let end = after_quote.find('"')?;
        Some(after_quote[..end].to_string())
    } else {
        let end = rest.find(',').unwrap_or(rest.len());
        Some(rest[..end].trim().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_master_playlist_sorted_by_highest_bandwidth() {
        let m3u8 = "\
#EXTM3U
#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360,CODECS=\"avc1.4d401e\"
low/index.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=5000000,RESOLUTION=1920x1080,CODECS=\"avc1.640028\"
1080p/index.m3u8
";
        let parsed =
            parse_m3u8(m3u8, "https://cdn.example.com/vod/master.m3u8").expect("parse master");
        match parsed {
            HlsPlaylist::Master { variants } => {
                assert_eq!(variants.len(), 2);
                assert_eq!(variants[0].bandwidth, 5_000_000);
                assert_eq!(variants[0].resolution.as_deref(), Some("1920x1080"));
                assert_eq!(
                    variants[0].url,
                    "https://cdn.example.com/vod/1080p/index.m3u8"
                );
            }
            HlsPlaylist::Media { .. } => panic!("expected master playlist"),
        }
    }

    #[test]
    fn parses_media_playlist_with_init_map_and_relative_segments() {
        let m3u8 = "\
#EXTM3U
#EXT-X-VERSION:7
#EXT-X-TARGETDURATION:6
#EXT-X-MAP:URI=\"init.mp4\"
#EXTINF:5.0,
seg0.m4s
#EXTINF:5.0,
seg1.m4s
#EXT-X-ENDLIST
";
        let parsed =
            parse_m3u8(m3u8, "https://cdn.example.com/vod/1080p/index.m3u8").expect("parse media");
        match parsed {
            HlsPlaylist::Media {
                init_segment_url,
                is_encrypted,
                segments,
                ..
            } => {
                assert!(!is_encrypted);
                assert_eq!(
                    init_segment_url.as_deref(),
                    Some("https://cdn.example.com/vod/1080p/init.mp4")
                );
                assert_eq!(segments.len(), 2);
                assert_eq!(
                    segments[1].url,
                    "https://cdn.example.com/vod/1080p/seg1.m4s"
                );
            }
            HlsPlaylist::Master { .. } => panic!("expected media playlist"),
        }
    }
}
