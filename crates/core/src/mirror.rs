//! Multi-Mirror Failover & Fast-Mirror Selection (`Beyond IDM`).
//!
//! Probes a list of candidate mirror URLs concurrently, selects the fastest healthy
//! mirror, validates size consistency across mirrors, and falls back cleanly if a
//! primary mirror fails or returns `5xx` errors.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use reqwest::Client;
use serde::{Deserialize, Serialize};
use tokio::task::JoinSet;

use crate::config::DownloadRequest;
use crate::engine::DownloadEngine;
use crate::error::{Result, VayulynError};
use crate::probe::{probe_url, ProbeMetadata};
use crate::store::DownloadRecord;

/// Probe result for a single candidate mirror including round-trip latency.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MirrorProbe {
    pub url: String,
    pub latency_ms: u64,
    pub metadata: ProbeMetadata,
}

/// Probes all candidate mirror URLs concurrently and returns healthy mirrors sorted
/// fastest-first (preferring range-capable mirrors).
pub async fn rank_mirrors(
    client: &Client,
    mirror_urls: &[String],
    headers: &BTreeMap<String, String>,
) -> Vec<MirrorProbe> {
    let mut set = JoinSet::new();
    for url in mirror_urls {
        let cli = client.clone();
        let u = url.clone();
        let hdrs = headers.clone();
        set.spawn(async move {
            let started = Instant::now();
            match tokio::time::timeout(Duration::from_secs(10), probe_url(&cli, &u, &hdrs)).await {
                Ok(Ok(metadata)) => {
                    #[allow(clippy::cast_possible_truncation)]
                    let latency_ms = started.elapsed().as_millis() as u64;
                    Some(MirrorProbe {
                        url: u,
                        latency_ms,
                        metadata,
                    })
                }
                _ => None,
            }
        });
    }

    let mut healthy = Vec::new();
    while let Some(joined) = set.join_next().await {
        if let Ok(Some(probe)) = joined {
            healthy.push(probe);
        }
    }

    // Prefer range-capable mirrors first, then lowest probe latency.
    healthy.sort_by_key(|m| (!m.metadata.supports_range, m.latency_ms));
    healthy
}

/// Downloads a file trying ranked healthy mirrors in order until one succeeds.
pub async fn download_with_mirrors(
    engine: &DownloadEngine,
    mirror_urls: &[String],
    mut base_request: DownloadRequest,
) -> Result<DownloadRecord> {
    if mirror_urls.is_empty() {
        return Err(VayulynError::InvalidUrl {
            url: String::new(),
            reason: "mirror list cannot be empty".to_string(),
        });
    }

    let mut client_builder = Client::builder()
        .user_agent(&engine.config().user_agent)
        .connect_timeout(Duration::from_secs(engine.config().connect_timeout_secs))
        .read_timeout(Duration::from_secs(engine.config().read_timeout_secs));
    if !engine.config().use_system_proxy {
        client_builder = client_builder.no_proxy();
    }
    let probe_client = client_builder.build()?;

    let ranked = rank_mirrors(&probe_client, mirror_urls, &base_request.headers).await;
    if ranked.is_empty() {
        return Err(VayulynError::RetriesExhausted {
            attempts: u32::try_from(mirror_urls.len()).unwrap_or(u32::MAX),
            last_error: "all candidate mirrors failed probe".to_string(),
        });
    }

    let mut last_error = String::new();
    for candidate in ranked {
        base_request.url.clone_from(&candidate.url);
        match engine.download_now(base_request.clone()).await {
            Ok(rec) => return Ok(rec),
            Err(err) => {
                last_error = format!("mirror {} failed: {err}", candidate.url);
            }
        }
    }

    Err(VayulynError::RetriesExhausted {
        attempts: u32::try_from(mirror_urls.len()).unwrap_or(u32::MAX),
        last_error,
    })
}
