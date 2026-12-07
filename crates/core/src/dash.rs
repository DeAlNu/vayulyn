//! MPEG-DASH (`.mpd`) manifest parser & dual-track (video + audio) stream helper.
//!
//! Extracts video and audio `Representation` entries from standard MPD XML manifests
//! (supporting `<BaseURL>` direct tracks), downloads the highest-bitrate video and
//! audio tracks in parallel, and muxes them losslessly via `FFmpeg` when available.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use reqwest::Client;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::error::{Result, VayulynError};
use crate::hooks::mux_video_and_audio_if_available;
use crate::io::{finalize_part_file, part_file_path, PartFileWriter};
use crate::probe::build_header_map;
use crate::sanitizer::sanitize_filename;

/// Media track type inside a DASH `.mpd` manifest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DashTrackKind {
    Video,
    Audio,
    Unknown,
}

/// Single DASH `Representation` track with resolved URL and quality metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DashRepresentation {
    pub id: String,
    pub kind: DashTrackKind,
    pub bandwidth: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub mime_type: Option<String>,
    pub base_url: String,
}

/// Parsed DASH manifest summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DashManifest {
    pub video_tracks: Vec<DashRepresentation>,
    pub audio_tracks: Vec<DashRepresentation>,
}

/// Lightweight zero-unsafe parser for DASH `.mpd` XML manifests with `<BaseURL>` tracks.
pub fn parse_mpd(xml: &str, manifest_url: &str) -> Result<DashManifest> {
    let base = Url::parse(manifest_url).map_err(|err| VayulynError::InvalidUrl {
        url: manifest_url.to_string(),
        reason: err.to_string(),
    })?;

    let mut video_tracks = Vec::new();
    let mut audio_tracks = Vec::new();

    // Split by `<AdaptationSet` blocks to preserve mimeType/contentType inheritance.
    for block in xml.split("<AdaptationSet").skip(1) {
        let block_body = block.split("</AdaptationSet>").next().unwrap_or(block);
        let set_header = block_body.split('>').next().unwrap_or("");
        let set_mime = extract_xml_attr(set_header, "mimeType");
        let set_ctype = extract_xml_attr(set_header, "contentType");

        for rep_chunk in block_body.split("<Representation").skip(1) {
            let rep_body = rep_chunk
                .split("</Representation>")
                .next()
                .unwrap_or(rep_chunk);
            let rep_header = rep_body.split('>').next().unwrap_or("");

            let Some(raw_base_url) = extract_tag_text(rep_body, "BaseURL") else {
                continue;
            };
            let Ok(resolved_url) = base.join(raw_base_url.trim()) else {
                continue;
            };

            let mime = extract_xml_attr(rep_header, "mimeType").or_else(|| set_mime.clone());
            let kind = classify_dash_kind(mime.as_deref(), set_ctype.as_deref());
            let bandwidth = extract_xml_attr(rep_header, "bandwidth")
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
            let width = extract_xml_attr(rep_header, "width").and_then(|v| v.parse::<u32>().ok());
            let height = extract_xml_attr(rep_header, "height").and_then(|v| v.parse::<u32>().ok());
            let id = extract_xml_attr(rep_header, "id").unwrap_or_else(|| "track".to_string());

            let rep = DashRepresentation {
                id,
                kind,
                bandwidth,
                width,
                height,
                mime_type: mime,
                base_url: resolved_url.to_string(),
            };

            match kind {
                DashTrackKind::Video => video_tracks.push(rep),
                DashTrackKind::Audio => audio_tracks.push(rep),
                DashTrackKind::Unknown => {}
            }
        }
    }

    video_tracks.sort_by_key(|r| std::cmp::Reverse(r.bandwidth));
    audio_tracks.sort_by_key(|r| std::cmp::Reverse(r.bandwidth));

    Ok(DashManifest {
        video_tracks,
        audio_tracks,
    })
}

/// Downloads the best video + audio track from a DASH `.mpd` manifest and muxes them
/// into a single `.mp4` via `FFmpeg` (or keeps the video track if no separate audio exists).
pub async fn download_dash_stream(
    client: &Client,
    mpd_url: &str,
    headers: &BTreeMap<String, String>,
    save_dir: impl AsRef<Path>,
    output_filename: &str,
) -> Result<PathBuf> {
    let header_map = build_header_map(headers);
    let resp = client
        .get(mpd_url)
        .headers(header_map.clone())
        .send()
        .await?;
    let status = resp.status();
    if !status.is_success() {
        return Err(VayulynError::HttpStatus {
            status: status.as_u16(),
            url: mpd_url.to_string(),
        });
    }
    let final_url = resp.url().to_string();
    let xml = resp.text().await?;
    let manifest = parse_mpd(&xml, &final_url)?;

    let best_video = manifest.video_tracks.first().ok_or_else(|| {
        VayulynError::Io(std::io::Error::other(
            "DASH manifest has no supported BaseURL video tracks",
        ))
    })?;

    let save_dir_ref = save_dir.as_ref();
    let safe_name = sanitize_filename(output_filename);
    let video_path = fetch_direct_track(
        client,
        &best_video.base_url,
        &header_map,
        save_dir_ref,
        &format!("video_{safe_name}"),
    )
    .await?;

    if let Some(best_audio) = manifest.audio_tracks.first() {
        let audio_path = fetch_direct_track(
            client,
            &best_audio.base_url,
            &header_map,
            save_dir_ref,
            &format!("audio_{safe_name}.m4a"),
        )
        .await?;
        let final_dest = save_dir_ref.join(&safe_name);
        return mux_video_and_audio_if_available(video_path, audio_path, final_dest).await;
    }

    let final_dest = save_dir_ref.join(&safe_name);
    finalize_part_file(video_path, final_dest).await
}

async fn fetch_direct_track(
    client: &Client,
    url: &str,
    headers: &reqwest::header::HeaderMap,
    save_dir: &Path,
    filename: &str,
) -> Result<PathBuf> {
    let resp = client.get(url).headers(headers.clone()).send().await?;
    if !resp.status().is_success() {
        return Err(VayulynError::HttpStatus {
            status: resp.status().as_u16(),
            url: url.to_string(),
        });
    }
    let bytes = resp.bytes().await?.to_vec();
    let part = part_file_path(save_dir, filename, &uuid::Uuid::new_v4().to_string());
    let writer = PartFileWriter::open(&part, Some(bytes.len() as u64), true)?;
    writer.write_all_at(0, bytes).await?;
    writer.sync_all().await?;
    Ok(part)
}

fn classify_dash_kind(mime: Option<&str>, content_type: Option<&str>) -> DashTrackKind {
    if let Some(m) = mime {
        if m.starts_with("video/") {
            return DashTrackKind::Video;
        }
        if m.starts_with("audio/") {
            return DashTrackKind::Audio;
        }
    }
    if let Some(c) = content_type {
        if c.eq_ignore_ascii_case("video") {
            return DashTrackKind::Video;
        }
        if c.eq_ignore_ascii_case("audio") {
            return DashTrackKind::Audio;
        }
    }
    DashTrackKind::Unknown
}

fn extract_xml_attr(tag_header: &str, attr_name: &str) -> Option<String> {
    let needle = format!("{attr_name}=\"");
    let start = tag_header.find(&needle)? + needle.len();
    let end = tag_header[start..].find('"')?;
    Some(tag_header[start..start + end].to_string())
}

fn extract_tag_text(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)?;
    Some(xml[start..start + end].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dash_mpd_video_and_audio_tracks() {
        let mpd = r#"
        <MPD>
          <Period>
            <AdaptationSet mimeType="video/mp4">
              <Representation id="v720" bandwidth="1800000" width="1280" height="720">
                <BaseURL>tracks/video_720p.mp4</BaseURL>
              </Representation>
              <Representation id="v1080" bandwidth="4500000" width="1920" height="1080">
                <BaseURL>tracks/video_1080p.mp4</BaseURL>
              </Representation>
            </AdaptationSet>
            <AdaptationSet contentType="audio" mimeType="audio/mp4">
              <Representation id="a128" bandwidth="128000">
                <BaseURL>tracks/audio_128k.m4a</BaseURL>
              </Representation>
            </AdaptationSet>
          </Period>
        </MPD>
        "#;

        let parsed = parse_mpd(mpd, "https://cdn.example.com/media/stream.mpd").expect("parse mpd");
        assert_eq!(parsed.video_tracks.len(), 2);
        assert_eq!(parsed.video_tracks[0].id, "v1080");
        assert_eq!(
            parsed.video_tracks[0].base_url,
            "https://cdn.example.com/media/tracks/video_1080p.mp4"
        );
        assert_eq!(parsed.audio_tracks.len(), 1);
        assert_eq!(
            parsed.audio_tracks[0].base_url,
            "https://cdn.example.com/media/tracks/audio_128k.m4a"
        );
    }
}
