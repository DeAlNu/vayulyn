//! Production async download engine with Dynamic Bisection, Zero-Assembly I/O,
//! SQLite WAL crash-safe checkpoints, Adaptive AIMD concurrency, and auto-retry.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use futures_util::StreamExt;
use reqwest::header::{HeaderValue, CONTENT_RANGE, CONTENT_TYPE, RANGE, RETRY_AFTER};
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, oneshot, watch, Mutex};
use tokio::task::JoinSet;
use uuid::Uuid;

use crate::batch::{verify_batch_urls_with_headers, VerifiedLink};

use crate::checksum::verify_file_checksum;
use crate::config::{validate_proxy_url, DownloadRequest, DuplicatePolicy, EngineConfig};
use crate::error::{Result, VayulynError};
use crate::io::{
    check_disk_space_for_file, ensure_writable_directory, finalize_part_file, part_file_path,
    PartFileWriter,
};
use crate::probe::{build_header_map, probe_url, ProbeMetadata};
use crate::resolver::{extract_fragment_filename, is_html_content_type, resolve_direct_download};
use crate::sanitizer::sanitize_filename;
use crate::segment::{Segment, SegmentPlanner};
use crate::store::{DownloadRecord, DownloadStatus, StateStore};
use crate::throttle::{AimdController, SpeedLimiter};

/// Real-time progress & technical telemetry snapshot emitted for UI/CLI consumers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadProgress {
    pub download_id: String,
    pub downloaded_bytes: u64,
    pub total_size: Option<u64>,
    pub speed_bps: u64,
    #[serde(default)]
    pub raw_speed_bps: u64,
    #[serde(default)]
    pub avg_speed_bps: u64,
    #[serde(default)]
    pub peak_speed_bps: u64,
    #[serde(default)]
    pub elapsed_secs: u64,
    #[serde(default)]
    pub retry_count: u32,
    pub eta_secs: Option<u64>,
    pub active_connections: usize,
    pub segments: Vec<Segment>,
}

/// Events broadcast by [`DownloadEngine`] to subscribers (Desktop UI, CLI, Daemon).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DownloadEvent {
    Added {
        record: Box<DownloadRecord>,
    },
    StateChanged {
        download_id: String,
        status: DownloadStatus,
        error_message: Option<String>,
    },
    Progress(DownloadProgress),
    Completed {
        download_id: String,
        final_path: PathBuf,
        verified_checksum: Option<String>,
    },
    Removed {
        download_id: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ControlSignal {
    Run,
    Pause,
    Cancel,
}

/// Strict FIFO async concurrency limiter supporting instant runtime resizing
/// and cooperative cancellation while waiting in the queue.
///
/// Callers receive a synchronous [`GateTicket`] *before* `tokio::spawn`, guaranteeing
/// exact FIFO execution order (`part01 -> part02 -> part03 -> part04 -> ...`).
struct GateState {
    active: usize,
    next_seq: u64,
    waiters: VecDeque<(u64, oneshot::Sender<()>)>,
}

struct ConcurrencyGate {
    max_limit: AtomicUsize,
    state: std::sync::Mutex<GateState>,
}

struct GateTicket {
    gate: Arc<ConcurrencyGate>,
    seq: u64,
    rx: Option<oneshot::Receiver<()>>,
    granted: bool,
    consumed: bool,
}

impl Drop for GateTicket {
    fn drop(&mut self) {
        if self.consumed {
            return;
        }
        if self.granted {
            self.gate.release_one();
            return;
        }
        let mut needs_dispatch = false;
        if let Ok(mut st) = self.gate.state.lock() {
            if let Some(pos) = st.waiters.iter().position(|(s, _)| *s == self.seq) {
                st.waiters.remove(pos);
            } else if let Some(rx) = self.rx.take() {
                drop(rx);
                // Slot might already have been granted to us right before Drop.
                needs_dispatch = true;
            }
        }
        if needs_dispatch {
            self.gate.dispatch_fifo();
        }
    }
}

struct ConcurrencyPermit {
    gate: Arc<ConcurrencyGate>,
}

impl Drop for ConcurrencyPermit {
    fn drop(&mut self) {
        self.gate.release_one();
    }
}

impl ConcurrencyGate {
    fn new(limit: usize) -> Self {
        Self {
            max_limit: AtomicUsize::new(limit.clamp(1, 16)),
            state: std::sync::Mutex::new(GateState {
                active: 0,
                next_seq: 1,
                waiters: VecDeque::new(),
            }),
        }
    }

    fn set_limit(&self, limit: usize) {
        self.max_limit.store(limit.clamp(1, 16), Ordering::SeqCst);
        self.dispatch_fifo();
    }

    fn limit(&self) -> usize {
        self.max_limit.load(Ordering::SeqCst)
    }

    fn release_one(&self) {
        if let Ok(mut st) = self.state.lock() {
            st.active = st.active.saturating_sub(1);
        }
        self.dispatch_fifo();
    }

    fn dispatch_fifo(&self) {
        let limit = self.max_limit.load(Ordering::SeqCst);
        if let Ok(mut st) = self.state.lock() {
            while st.active < limit {
                let Some((_seq, tx)) = st.waiters.pop_front() else {
                    break;
                };
                st.active += 1;
                if tx.send(()).is_err() {
                    // Waiter was already cancelled/dropped; reclaim slot immediately for next FIFO item.
                    st.active = st.active.saturating_sub(1);
                }
            }
        }
    }

    fn enqueue(self: &Arc<Self>) -> GateTicket {
        let limit = self.max_limit.load(Ordering::SeqCst);
        if let Ok(mut st) = self.state.lock() {
            let seq = st.next_seq;
            st.next_seq = st.next_seq.wrapping_add(1);
            if st.active < limit && st.waiters.is_empty() {
                st.active += 1;
                return GateTicket {
                    gate: Arc::clone(self),
                    seq,
                    rx: None,
                    granted: true,
                    consumed: false,
                };
            }
            let (tx, rx) = oneshot::channel();
            st.waiters.push_back((seq, tx));
            return GateTicket {
                gate: Arc::clone(self),
                seq,
                rx: Some(rx),
                granted: false,
                consumed: false,
            };
        }
        GateTicket {
            gate: Arc::clone(self),
            seq: 0,
            rx: None,
            granted: true,
            consumed: false,
        }
    }
}

impl GateTicket {
    async fn wait(
        mut self,
        ctrl_rx: &mut watch::Receiver<ControlSignal>,
    ) -> Result<ConcurrencyPermit> {
        if self.granted {
            self.consumed = true;
            match *ctrl_rx.borrow() {
                ControlSignal::Pause => {
                    self.gate.release_one();
                    return Err(VayulynError::Paused);
                }
                ControlSignal::Cancel => {
                    self.gate.release_one();
                    return Err(VayulynError::Cancelled);
                }
                ControlSignal::Run => {
                    return Ok(ConcurrencyPermit {
                        gate: Arc::clone(&self.gate),
                    });
                }
            }
        }

        let Some(mut rx) = self.rx.take() else {
            self.consumed = true;
            return Ok(ConcurrencyPermit {
                gate: Arc::clone(&self.gate),
            });
        };

        loop {
            match *ctrl_rx.borrow() {
                ControlSignal::Pause => {
                    self.remove_from_waiters();
                    self.consumed = true;
                    return Err(VayulynError::Paused);
                }
                ControlSignal::Cancel => {
                    self.remove_from_waiters();
                    self.consumed = true;
                    return Err(VayulynError::Cancelled);
                }
                ControlSignal::Run => {}
            }

            tokio::select! {
                res = &mut rx => {
                    self.consumed = true;
                    if res.is_ok() {
                        match *ctrl_rx.borrow() {
                            ControlSignal::Pause => {
                                self.gate.release_one();
                                return Err(VayulynError::Paused);
                            }
                            ControlSignal::Cancel => {
                                self.gate.release_one();
                                return Err(VayulynError::Cancelled);
                            }
                            ControlSignal::Run => {
                                return Ok(ConcurrencyPermit {
                                    gate: Arc::clone(&self.gate),
                                });
                            }
                        }
                    }
                    return Err(VayulynError::Cancelled);
                }
                changed = ctrl_rx.changed() => {
                    if changed.is_err() {
                        self.remove_from_waiters();
                        self.consumed = true;
                        return Err(VayulynError::Cancelled);
                    }
                }
            }
        }
    }

    fn remove_from_waiters(&self) {
        if let Ok(mut st) = self.gate.state.lock() {
            if let Some(pos) = st.waiters.iter().position(|(s, _)| *s == self.seq) {
                st.waiters.remove(pos);
            }
        }
    }
}

/// Builds a configured `reqwest::Client` after validating any explicit proxy URL.
fn build_http_client(config: &EngineConfig) -> Result<Client> {
    build_http_client_inner(config, false)
}

/// Builds the dedicated segmented transfer client (defaults to independent HTTP/1.1 TCP
/// sockets so a single slow segment never Head-of-Line blocks sibling workers/files).
fn build_data_http_client(config: &EngineConfig) -> Result<Client> {
    build_http_client_inner(config, config.prefer_http1_for_segments)
}

fn build_http_client_inner(config: &EngineConfig, http1_only: bool) -> Result<Client> {
    if let Some(ref proxy_raw) = config.proxy_url {
        validate_proxy_url(proxy_raw)?;
    }
    let mut builder = Client::builder()
        .user_agent(&config.user_agent)
        .connect_timeout(Duration::from_secs(config.connect_timeout_secs))
        .read_timeout(Duration::from_secs(config.read_timeout_secs))
        .pool_max_idle_per_host(32)
        .redirect(reqwest::redirect::Policy::limited(10));
    if http1_only {
        builder = builder.http1_only();
    }
    if let Some(ref proxy_raw) = config.proxy_url {
        if !proxy_raw.trim().is_empty() {
            let proxy = reqwest::Proxy::all(proxy_raw.trim())?;
            builder = builder.proxy(proxy);
        }
    } else if !config.use_system_proxy {
        builder = builder.no_proxy();
    }
    Ok(builder.build()?)
}

/// User-synced browser session headers (`Cookie`, `User-Agent`, `Referer`, `Authorization`)
/// scoped to a host (and inherited automatically by subdomains like `dl1.host.co`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DomainSession {
    pub host: String,
    pub headers: BTreeMap<String, String>,
    pub updated_at: DateTime<Utc>,
}

fn normalize_session_host(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_lowercase();
    let host_only = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        url::Url::parse(&trimmed)
            .ok()
            .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
            .unwrap_or(trimmed)
    } else {
        trimmed
    };
    host_only
        .strip_prefix("www.")
        .unwrap_or(&host_only)
        .trim_end_matches('.')
        .to_string()
}

fn filter_session_headers(raw: BTreeMap<String, String>) -> BTreeMap<String, String> {
    raw.into_iter()
        .filter(|(k, v)| {
            !v.trim().is_empty()
                && matches!(
                    k.to_ascii_lowercase().as_str(),
                    "cookie" | "user-agent" | "referer" | "authorization" | "origin"
                )
        })
        .collect()
}

fn expects_html_file(filename: &str) -> bool {
    std::path::Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "html" | "htm" | "xhtml" | "mhtml"
            )
        })
}

fn parse_content_range_start(value: &str) -> Option<u64> {
    let rest = value.trim().strip_prefix("bytes ")?;
    let range_part = rest.split('/').next()?.trim();
    let start_str = range_part.split('-').next()?.trim();
    start_str.parse::<u64>().ok()
}

/// Core orchestrator managing download lifecycles, concurrency, persistence, and events.
#[derive(Clone)]
pub struct DownloadEngine {
    config: Arc<std::sync::RwLock<EngineConfig>>,
    client: Arc<std::sync::RwLock<Client>>,
    data_client: Arc<std::sync::RwLock<Client>>,
    store: StateStore,
    global_limiter: Arc<SpeedLimiter>,
    concurrency_gate: Arc<ConcurrencyGate>,
    domain_sessions: Arc<std::sync::RwLock<HashMap<String, DomainSession>>>,
    duplicate_policies: Arc<Mutex<HashMap<String, DuplicatePolicy>>>,
    controls: Arc<Mutex<HashMap<String, watch::Sender<ControlSignal>>>>,
    events_tx: broadcast::Sender<DownloadEvent>,
}

impl DownloadEngine {
    /// Initializes the download engine, opens the SQLite WAL store, and recovers any
    /// downloads interrupted by a previous crash.
    pub fn new(config: EngineConfig) -> Result<Self> {
        let client = build_http_client(&config)?;
        let data_client = build_data_http_client(&config)?;

        let store = StateStore::open(&config.database_path)?;
        let _ = store.recover_interrupted()?;

        let global_limiter = Arc::new(SpeedLimiter::new(config.global_speed_limit_bps));
        let concurrency_gate = Arc::new(ConcurrencyGate::new(config.max_concurrent_downloads));
        let (events_tx, _) = broadcast::channel(512);

        Ok(Self {
            config: Arc::new(std::sync::RwLock::new(config)),
            client: Arc::new(std::sync::RwLock::new(client)),
            data_client: Arc::new(std::sync::RwLock::new(data_client)),
            store,
            global_limiter,
            concurrency_gate,
            domain_sessions: Arc::new(std::sync::RwLock::new(HashMap::new())),
            duplicate_policies: Arc::new(Mutex::new(HashMap::new())),
            controls: Arc::new(Mutex::new(HashMap::new())),
            events_tx,
        })
    }

    /// Rebuilds the shared HTTP clients cleanly, dropping any stale pooled sockets
    /// left behind after a Wi-Fi/VPN reconnect or network switch.
    pub fn reset_connection_pool(&self) {
        let cfg = self.config();
        if let Ok(fresh) = build_http_client(&cfg) {
            if let Ok(mut guard) = self.client.write() {
                *guard = fresh;
            }
        }
        if let Ok(fresh_data) = build_data_http_client(&cfg) {
            if let Ok(mut guard) = self.data_client.write() {
                *guard = fresh_data;
            }
        }
    }

    /// Returns a cloned handle to the segmented transfer HTTP client.
    #[must_use]
    pub fn data_http_client(&self) -> Client {
        self.data_client
            .read()
            .map_or_else(|_| self.http_client(), |g| g.clone())
    }

    /// Stores or updates browser session headers for a domain (e.g. synced from the Vayulyn Extension).
    pub fn set_domain_session(&self, host: &str, headers: BTreeMap<String, String>) {
        let key = normalize_session_host(host);
        let filtered = filter_session_headers(headers);
        if key.is_empty() || filtered.is_empty() {
            return;
        }
        if let Ok(mut guard) = self.domain_sessions.write() {
            guard.insert(
                key.clone(),
                DomainSession {
                    host: key,
                    headers: filtered,
                    updated_at: Utc::now(),
                },
            );
        }
    }

    /// Removes stored browser session headers for `host`.
    pub fn remove_domain_session(&self, host: &str) {
        let key = normalize_session_host(host);
        if let Ok(mut guard) = self.domain_sessions.write() {
            guard.remove(&key);
        }
    }

    /// Lists all active stored domain sessions ordered newest-first.
    #[must_use]
    pub fn list_domain_sessions(&self) -> Vec<DomainSession> {
        let mut list: Vec<DomainSession> = self
            .domain_sessions
            .read()
            .map_or_default(|g| g.values().cloned().collect());
        list.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
        list
    }

    /// Merges matching stored domain session headers (exact host or parent domain suffix)
    /// underneath any explicit request headers (explicit headers take precedence).
    #[must_use]
    pub fn headers_for_url(
        &self,
        url: &str,
        explicit: &BTreeMap<String, String>,
    ) -> BTreeMap<String, String> {
        let mut merged = BTreeMap::new();
        let req_host = normalize_session_host(url);
        if !req_host.is_empty() {
            if let Ok(guard) = self.domain_sessions.read() {
                // First match parent domain suffix (e.g. `dl1.host.co` inherits `host.co`),
                // then override with exact host match if present.
                let mut best_parent: Option<(&str, &DomainSession)> = None;
                for (k, sess) in guard.iter() {
                    if req_host == *k {
                        best_parent = Some((k.as_str(), sess));
                        break;
                    }
                    if req_host.ends_with(&format!(".{k}"))
                        && best_parent.is_none_or(|(prev, _)| k.len() > prev.len())
                    {
                        best_parent = Some((k.as_str(), sess));
                    }
                }
                if let Some((_, sess)) = best_parent {
                    for (hk, hv) in &sess.headers {
                        merged.insert(hk.clone(), hv.clone());
                    }
                }
            }
        }
        for (hk, hv) in explicit {
            merged.insert(hk.clone(), hv.clone());
        }
        merged
    }

    /// Verifies a batch of URLs using polite per-host throttling, the CAPTCHA circuit-breaker,
    /// and automatic per-domain browser session headers.
    pub async fn verify_batch_urls(
        &self,
        urls: &[String],
        extra_headers: &BTreeMap<String, String>,
        max_concurrency: usize,
        resolve_hosters: bool,
    ) -> Vec<VerifiedLink> {
        let client = self.http_client();
        let pairs: Vec<(String, BTreeMap<String, String>)> = urls
            .iter()
            .map(|u| (u.clone(), self.headers_for_url(u, extra_headers)))
            .collect();
        verify_batch_urls_with_headers(&client, &pairs, max_concurrency, resolve_hosters).await
    }

    /// Subscribes to live [`DownloadEvent`] updates.
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<DownloadEvent> {
        self.events_tx.subscribe()
    }

    /// Returns a cloned snapshot of the current live engine configuration.
    #[must_use]
    pub fn config(&self) -> EngineConfig {
        self.config
            .read()
            .map_or_else(|_| EngineConfig::default(), |g| g.clone())
    }

    /// Returns a cloned handle to the shared HTTP client (cheap `Arc` clone).
    #[must_use]
    pub fn http_client(&self) -> Client {
        self.client
            .read()
            .map_or_else(|_| Client::new(), |g| g.clone())
    }

    /// Atomically updates runtime configuration and hot-reloads the HTTP client
    /// (proxy, timeouts, User-Agent), speed limiter, and concurrency gate without restart.
    pub fn update_runtime_config(&self, updater: impl FnOnce(&mut EngineConfig)) -> Result<()> {
        let mut next = self.config();
        let old_proxy = next.proxy_url.clone();
        let old_use_sys = next.use_system_proxy;
        let old_connect = next.connect_timeout_secs;
        let old_read = next.read_timeout_secs;
        let old_ua = next.user_agent.clone();
        let old_h1 = next.prefer_http1_for_segments;

        updater(&mut next);

        if let Some(ref proxy_raw) = next.proxy_url {
            validate_proxy_url(proxy_raw)?;
        }

        let needs_client_rebuild = old_proxy != next.proxy_url
            || old_use_sys != next.use_system_proxy
            || old_connect != next.connect_timeout_secs
            || old_read != next.read_timeout_secs
            || old_ua != next.user_agent;
        let needs_data_rebuild = needs_client_rebuild || old_h1 != next.prefer_http1_for_segments;

        let new_client = if needs_client_rebuild {
            Some(build_http_client(&next)?)
        } else {
            None
        };
        let new_data_client = if needs_data_rebuild {
            Some(build_data_http_client(&next)?)
        } else {
            None
        };

        self.global_limiter.set_limit(next.global_speed_limit_bps);
        self.concurrency_gate
            .set_limit(next.max_concurrent_downloads);

        if let Some(client) = new_client {
            if let Ok(mut guard) = self.client.write() {
                *guard = client;
            }
        }
        if let Some(dc) = new_data_client {
            if let Ok(mut guard) = self.data_client.write() {
                *guard = dc;
            }
        }
        if let Ok(mut guard) = self.config.write() {
            *guard = next;
        }
        Ok(())
    }

    /// Updates the global speed limit at runtime (`None` = unlimited).
    pub fn set_global_speed_limit(&self, limit_bps: Option<u64>) {
        self.global_limiter.set_limit(limit_bps);
        if let Ok(mut guard) = self.config.write() {
            guard.global_speed_limit_bps = limit_bps;
        }
    }

    /// Updates the maximum number of concurrent active downloads immediately at runtime (`1..=16`).
    pub fn set_max_concurrent_downloads(&self, limit: usize) {
        let clamped = limit.clamp(1, 16);
        self.concurrency_gate.set_limit(clamped);
        if let Ok(mut guard) = self.config.write() {
            guard.max_concurrent_downloads = clamped;
        }
    }

    /// Returns the current live maximum concurrent downloads limit.
    #[must_use]
    pub fn max_concurrent_downloads(&self) -> usize {
        self.concurrency_gate.limit()
    }

    /// Returns the number of currently tracked active/waiting downloads in memory.
    pub async fn active_count(&self) -> usize {
        self.controls.lock().await.len()
    }

    /// Signals every active/queued download to pause and waits briefly (up to 4s) for
    /// workers to checkpoint segments to SQLite WAL and flush `.vayulyn.part` files.
    pub async fn pause_all(&self) -> usize {
        let count = {
            let map = self.controls.lock().await;
            for tx in map.values() {
                let _ = tx.send(ControlSignal::Pause);
            }
            map.len()
        };
        if count > 0 {
            let deadline = Instant::now() + Duration::from_secs(4);
            while Instant::now() < deadline {
                if self.controls.lock().await.is_empty() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
        count
    }

    /// Checks whether a non-failed download with the same normalized URL already exists.
    pub fn find_active_duplicate(&self, url: &str) -> Result<Option<DownloadRecord>> {
        let normalized = url.trim();
        if normalized.is_empty() {
            return Ok(None);
        }
        let list = self.store.list_downloads()?;
        Ok(list.into_iter().find(|rec| {
            rec.status != DownloadStatus::Failed
                && (rec.url.trim() == normalized || rec.final_url.trim() == normalized)
        }))
    }

    /// Persists an externally managed download record (e.g., `yt-dlp` media job) in SQLite.
    pub fn upsert_external_record(&self, rec: &DownloadRecord) -> Result<()> {
        self.store.upsert_download(rec)
    }

    /// Removes a record from SQLite without touching files on disk.
    pub fn delete_record_only(&self, download_id: &str) -> Result<()> {
        self.store.delete_download(download_id)
    }

    /// Probes a URL without adding it to the download queue.
    pub async fn probe(
        &self,
        url: &str,
        headers: &BTreeMap<String, String>,
    ) -> Result<ProbeMetadata> {
        let client = self.http_client();
        let merged = self.headers_for_url(url, headers);
        probe_url(&client, url, &merged).await
    }

    /// Lists all persisted downloads ordered newest-first.
    pub fn list_downloads(&self) -> Result<Vec<DownloadRecord>> {
        self.store.list_downloads()
    }

    /// Loads a single download record by ID.
    pub fn get_download(&self, download_id: &str) -> Result<Option<DownloadRecord>> {
        self.store.get_download(download_id)
    }

    /// Loads persisted segments for a download (for UI visualization).
    pub fn get_segments(&self, download_id: &str) -> Result<Vec<Segment>> {
        self.store.load_segments(download_id)
    }

    /// Probes (and resolves if a file-hoster landing page) the URL, persists a new download record,
    /// and returns it (status `Queued`).
    pub async fn add_download(&self, req: DownloadRequest) -> Result<DownloadRecord> {
        let cfg = self.config();
        let client = self.http_client();
        let req_headers = self.headers_for_url(&req.url, &req.headers);
        let resolved = resolve_direct_download(&client, &req.url, &req_headers).await?;
        let meta = resolved.metadata;
        let id = Uuid::new_v4().to_string();
        let save_dir = req
            .save_dir
            .unwrap_or_else(|| cfg.default_download_dir.clone());
        let filename = req
            .filename
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(sanitize_filename)
            .unwrap_or(meta.filename);
        let part_dir = cfg.temp_download_dir.as_deref().unwrap_or(&save_dir);
        let part_path = part_file_path(part_dir, &filename, &id);
        let final_path = save_dir.join(&filename);
        let now = Utc::now();

        let mut merged_headers = req.headers;
        for (k, v) in resolved.extra_headers {
            merged_headers.entry(k).or_insert(v);
        }
        let referrer_page_url = req
            .referrer_page_url
            .or_else(|| resolved.was_resolved.then(|| req.url.clone()));

        let effective_conns = cfg.resolve_connections_for_url(&req.url, req.max_connections);
        let rec = DownloadRecord {
            id: id.clone(),
            url: req.url,
            final_url: resolved.direct_url,
            referrer_page_url,
            save_dir,
            filename,
            part_path,
            final_path,
            total_size: meta.content_length,
            downloaded_bytes: 0,
            supports_range: meta.supports_range,
            etag: meta.etag,
            last_modified: meta.last_modified,
            content_type: meta.content_type,
            status: DownloadStatus::Queued,
            error_message: None,
            headers: merged_headers,
            max_connections: effective_conns,
            speed_limit_bps: req.speed_limit_bps,
            expected_checksum: req.expected_checksum,
            verified_checksum: None,
            created_at: now,
            updated_at: now,
        };

        self.store.upsert_download(&rec)?;
        let _ = self.events_tx.send(DownloadEvent::Added {
            record: Box::new(rec.clone()),
        });
        Ok(rec)
    }

    /// Instantly queues a download into SQLite without blocking on network probing.
    ///
    /// Designed for large multi-part batches (e.g., 50+ hoster links): items appear in the UI
    /// immediately as `Queued`, and each item resolves its fresh direct link Just-In-Time right
    /// when its concurrency slot opens.
    pub async fn queue_download_lazy(
        &self,
        req: DownloadRequest,
        known_size: Option<u64>,
        supports_range: bool,
        duplicate_policy: DuplicatePolicy,
    ) -> Result<DownloadRecord> {
        let cfg = self.config();
        let id = Uuid::new_v4().to_string();
        let save_dir = req
            .save_dir
            .unwrap_or_else(|| cfg.default_download_dir.clone());
        let filename = req
            .filename
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(sanitize_filename)
            .or_else(|| extract_fragment_filename(&req.url))
            .unwrap_or_else(|| ProbeMetadata::filename_from_url(&req.url));
        let part_dir = cfg.temp_download_dir.as_deref().unwrap_or(&save_dir);
        let part_path = part_file_path(part_dir, &filename, &id);
        let final_path = save_dir.join(&filename);
        let now = Utc::now();

        let already_complete = duplicate_policy == DuplicatePolicy::Skip
            && std::fs::metadata(&final_path).is_ok_and(|m| {
                m.is_file() && m.len() > 0 && known_size.is_none_or(|expected| m.len() == expected)
            });

        let (status, downloaded_bytes, total_size) = if already_complete {
            let disk_len = std::fs::metadata(&final_path).map_or(0, |m| m.len());
            (DownloadStatus::Completed, disk_len, Some(disk_len))
        } else {
            (DownloadStatus::Queued, 0, known_size)
        };

        let effective_conns = cfg.resolve_connections_for_url(&req.url, req.max_connections);
        let rec = DownloadRecord {
            id: id.clone(),
            url: req.url,
            final_url: String::new(),
            referrer_page_url: req.referrer_page_url,
            save_dir,
            filename,
            part_path,
            final_path,
            total_size,
            downloaded_bytes,
            supports_range,
            etag: None,
            last_modified: None,
            content_type: None,
            status,
            error_message: None,
            headers: req.headers,
            max_connections: effective_conns,
            speed_limit_bps: req.speed_limit_bps,
            expected_checksum: req.expected_checksum,
            verified_checksum: None,
            created_at: now,
            updated_at: now,
        };

        self.store.upsert_download(&rec)?;
        if duplicate_policy != DuplicatePolicy::Rename {
            let mut policies = self.duplicate_policies.lock().await;
            policies.insert(id.clone(), duplicate_policy);
        }
        let _ = self.events_tx.send(DownloadEvent::Added {
            record: Box::new(rec.clone()),
        });
        Ok(rec)
    }

    /// Convenience helper: adds a download and immediately runs it to completion.
    pub async fn download_now(&self, req: DownloadRequest) -> Result<DownloadRecord> {
        let rec = self.add_download(req).await?;
        self.start_and_wait(&rec.id).await
    }

    /// Updates target destination folder & filename for an existing download
    /// (supports live pre-download dialog commits; moves completed file atomically if already finished).
    pub async fn update_destination(
        &self,
        download_id: &str,
        new_save_dir: PathBuf,
        new_filename: String,
    ) -> Result<DownloadRecord> {
        let mut rec = self
            .store
            .get_download(download_id)?
            .ok_or_else(|| VayulynError::NotFound(download_id.to_string()))?;

        let clean_name = sanitize_filename(&new_filename);
        let old_final = rec.final_path.clone();
        let new_final = new_save_dir.join(&clean_name);
        rec.save_dir = new_save_dir;
        rec.filename = clean_name;
        rec.final_path.clone_from(&new_final);
        rec.updated_at = Utc::now();

        if rec.status == DownloadStatus::Completed && old_final != new_final && old_final.exists() {
            let moved = finalize_part_file(old_final, new_final).await?;
            rec.final_path = moved;
        }

        self.store.upsert_download(&rec)?;
        let _ = self.events_tx.send(DownloadEvent::Added {
            record: Box::new(rec.clone()),
        });
        Ok(rec)
    }

    /// Resets a download record and restarts it from byte 0 (IDM-style Redownload).
    pub async fn redownload(&self, download_id: &str) -> Result<DownloadRecord> {
        self.cancel(download_id).await?;
        tokio::time::sleep(Duration::from_millis(80)).await;
        let mut rec = self
            .store
            .get_download(download_id)?
            .ok_or_else(|| VayulynError::NotFound(download_id.to_string()))?;

        let _ = std::fs::remove_file(&rec.part_path);
        let _ = self.store.save_segments(download_id, &[], 0);
        rec.downloaded_bytes = 0;
        rec.status = DownloadStatus::Queued;
        rec.error_message = None;
        rec.verified_checksum = None;
        rec.updated_at = Utc::now();
        self.store.upsert_download(&rec)?;
        self.emit_state(&rec);
        self.start_background(download_id)?;
        Ok(rec)
    }

    /// Starts or resumes a download asynchronously in strict FIFO order (non-blocking).
    pub fn start_background(&self, download_id: &str) -> Result<()> {
        if self.store.get_download(download_id)?.is_none() {
            return Err(VayulynError::NotFound(download_id.to_string()));
        }
        // Acquire the active Tokio runtime handle BEFORE claiming a FIFO ticket so callers
        // outside a Tokio context receive an error instead of panicking (especially critical
        // under `panic = "abort"` release builds) and never leak a queue ticket.
        let handle = tokio::runtime::Handle::try_current().map_err(|_| {
            VayulynError::Io(std::io::Error::other(
                "start_background must be called from within a Tokio runtime context",
            ))
        })?;
        // Synchronously claim a strict FIFO ticket BEFORE spawning so `part01..part09`
        // ALWAYS execute in exact insertion order (`01,02,03 -> 04 -> 05 -> 06`).
        let ticket = self.concurrency_gate.enqueue();
        let engine = self.clone();
        let id = download_id.to_string();
        handle.spawn(async move {
            let _ = engine.start_and_wait_with_ticket(&id, ticket).await;
        });
        Ok(())
    }

    /// Starts or resumes a download and awaits its terminal outcome (`Completed`, `Paused`, or error).
    pub async fn start_and_wait(&self, download_id: &str) -> Result<DownloadRecord> {
        let ticket = self.concurrency_gate.enqueue();
        self.start_and_wait_with_ticket(download_id, ticket).await
    }

    async fn start_and_wait_with_ticket(
        &self,
        download_id: &str,
        ticket: GateTicket,
    ) -> Result<DownloadRecord> {
        let mut rec = self
            .store
            .get_download(download_id)?
            .ok_or_else(|| VayulynError::NotFound(download_id.to_string()))?;

        if rec.status == DownloadStatus::Completed && rec.final_path.exists() {
            return Ok(rec);
        }

        let (ctrl_tx, mut ctrl_rx) = watch::channel(ControlSignal::Run);
        {
            let mut map = self.controls.lock().await;
            if map.contains_key(download_id) {
                return Ok(rec);
            }
            map.insert(download_id.to_string(), ctrl_tx);
        }

        let permit_res = ticket.wait(&mut ctrl_rx).await;
        let _permit = match permit_res {
            Ok(p) => p,
            Err(err) => {
                let mut map = self.controls.lock().await;
                map.remove(download_id);
                if matches!(err, VayulynError::Paused) {
                    rec.status = DownloadStatus::Paused;
                    rec.error_message = None;
                    rec.updated_at = Utc::now();
                    let _ = self.store.upsert_download(&rec);
                    self.emit_state(&rec);
                }
                return Err(err);
            }
        };

        let outcome = self.execute_download(&mut rec, ctrl_rx).await;

        {
            let mut map = self.controls.lock().await;
            map.remove(download_id);
        }
        {
            let mut policies = self.duplicate_policies.lock().await;
            policies.remove(download_id);
        }

        match outcome {
            Ok(()) => Ok(rec),
            Err(VayulynError::Paused) => {
                rec.status = DownloadStatus::Paused;
                rec.error_message = None;
                rec.updated_at = Utc::now();
                let _ = self.store.upsert_download(&rec);
                self.emit_state(&rec);
                Err(VayulynError::Paused)
            }
            Err(VayulynError::Cancelled) => {
                rec.status = DownloadStatus::Paused;
                rec.error_message = Some("Cancelled".to_string());
                rec.updated_at = Utc::now();
                let _ = self.store.upsert_download(&rec);
                self.emit_state(&rec);
                Err(VayulynError::Cancelled)
            }
            Err(err @ VayulynError::LinkExpired { .. }) => {
                rec.status = DownloadStatus::LinkExpired;
                rec.error_message = Some(err.to_string());
                rec.updated_at = Utc::now();
                let _ = self.store.upsert_download(&rec);
                self.emit_state(&rec);
                Err(err)
            }
            Err(err) => {
                rec.status = DownloadStatus::Failed;
                rec.error_message = Some(err.to_string());
                rec.updated_at = Utc::now();
                let _ = self.store.upsert_download(&rec);
                self.emit_state(&rec);
                Err(err)
            }
        }
    }

    /// Signals an active download to pause cleanly after checkpointing progress to SQLite WAL.
    pub async fn pause(&self, download_id: &str) -> Result<()> {
        let map = self.controls.lock().await;
        if let Some(tx) = map.get(download_id) {
            let _ = tx.send(ControlSignal::Pause);
        }
        Ok(())
    }

    /// Signals an active download to cancel.
    pub async fn cancel(&self, download_id: &str) -> Result<()> {
        let map = self.controls.lock().await;
        if let Some(tx) = map.get(download_id) {
            let _ = tx.send(ControlSignal::Cancel);
        }
        Ok(())
    }

    /// Swaps in a fresh signed URL & optional headers (One-Click Smart Link Refresh).
    pub async fn refresh_link(
        &self,
        download_id: &str,
        new_url: &str,
        new_headers: Option<&BTreeMap<String, String>>,
    ) -> Result<()> {
        self.pause(download_id).await?;
        self.store.refresh_link(download_id, new_url, new_headers)
    }

    /// Deletes a download record from SQLite and optionally removes disk files.
    pub async fn delete_download(&self, download_id: &str, delete_files: bool) -> Result<()> {
        self.cancel(download_id).await?;
        if let Some(rec) = self.store.get_download(download_id)? {
            if delete_files {
                let _ = std::fs::remove_file(&rec.part_path);
                if rec.status == DownloadStatus::Completed {
                    let _ = std::fs::remove_file(&rec.final_path);
                }
            }
        }
        self.store.delete_download(download_id)?;
        let _ = self.events_tx.send(DownloadEvent::Removed {
            download_id: download_id.to_string(),
        });
        Ok(())
    }

    #[allow(clippy::too_many_lines)]
    async fn execute_download(
        &self,
        rec: &mut DownloadRecord,
        ctrl_rx: watch::Receiver<ControlSignal>,
    ) -> Result<()> {
        let dup_policy = {
            let policies = self.duplicate_policies.lock().await;
            policies.get(&rec.id).copied().unwrap_or_default()
        };

        let client = self.http_client();
        let cfg = self.config();

        // Re-validate metadata before resuming partially downloaded files, OR perform
        // Just-In-Time direct link resolution for lazy-queued / file-hoster landing URLs.
        let mut saved_segments = self.store.load_segments(&rec.id)?;
        // Self-heal if user/cleaner deleted the `.vayulyn.part` file externally while SQLite
        // still holds old segment checkpoints.
        if !saved_segments.is_empty() && !rec.part_path.exists() {
            saved_segments.clear();
            rec.downloaded_bytes = 0;
            let _ = self.store.save_segments(&rec.id, &[], 0);
        }
        let is_resuming = !saved_segments.is_empty() && rec.part_path.exists();
        let needs_jit_resolve = !is_resuming
            && (rec.final_url.is_empty()
                || rec.total_size.is_none()
                || is_html_content_type(rec.content_type.as_deref())
                || rec.url.contains('#'));

        if needs_jit_resolve {
            rec.status = DownloadStatus::Probing;
            rec.error_message = None;
            rec.updated_at = Utc::now();
            self.store.upsert_download(rec)?;
            self.emit_state(rec);

            let resolved_headers = self.headers_for_url(&rec.url, &rec.headers);
            let resolved = resolve_direct_download(&client, &rec.url, &resolved_headers).await?;
            rec.final_url = resolved.direct_url;
            rec.total_size = resolved.metadata.content_length;
            rec.supports_range = resolved.metadata.supports_range;
            rec.etag = resolved.metadata.etag;
            rec.last_modified = resolved.metadata.last_modified;
            rec.content_type = resolved.metadata.content_type;
            if resolved.was_resolved && rec.referrer_page_url.is_none() {
                rec.referrer_page_url = Some(rec.url.clone());
            }
            for (k, v) in resolved.extra_headers {
                rec.headers.entry(k).or_insert(v);
            }

            // Keep an explicit/fragment filename if present; otherwise adopt server's resolved filename.
            let current_has_ext = std::path::Path::new(&rec.filename).extension().is_some();
            if !current_has_ext || rec.filename == "download.bin" {
                rec.filename = sanitize_filename(&resolved.metadata.filename);
                rec.final_path = rec.save_dir.join(&rec.filename);
            }

            // If DuplicatePolicy::Skip and the destination file already matches the verified byte length,
            // complete cleanly without re-downloading.
            if dup_policy == DuplicatePolicy::Skip {
                if let Ok(meta) = std::fs::metadata(&rec.final_path) {
                    if meta.is_file()
                        && meta.len() > 0
                        && rec.total_size.is_none_or(|sz| meta.len() == sz)
                    {
                        rec.downloaded_bytes = meta.len();
                        rec.total_size = Some(meta.len());
                        rec.status = DownloadStatus::Completed;
                        rec.error_message = None;
                        rec.updated_at = Utc::now();
                        self.store.upsert_download(rec)?;
                        let _ = self.events_tx.send(DownloadEvent::Completed {
                            download_id: rec.id.clone(),
                            final_path: rec.final_path.clone(),
                            verified_checksum: None,
                        });
                        return Ok(());
                    }
                }
            }

            self.store.upsert_download(rec)?;
        } else if is_resuming {
            rec.status = DownloadStatus::Probing;
            rec.error_message = None;
            rec.updated_at = Utc::now();
            self.store.upsert_download(rec)?;
            self.emit_state(rec);

            let resolved_headers = self.headers_for_url(&rec.url, &rec.headers);
            let resolved = resolve_direct_download(&client, &rec.url, &resolved_headers).await?;
            validate_resume_consistency(rec, &resolved.metadata)?;
            rec.final_url = resolved.direct_url;
            for (k, v) in resolved.extra_headers {
                rec.headers.entry(k).or_insert(v);
            }
        }

        // Pre-flight destination writability & free disk space checks (prevents mid-transfer surprises).
        ensure_writable_directory(&rec.save_dir)?;
        if let Some(total_size) = rec.total_size.filter(|&s| s > 0) {
            let existing_len = std::fs::metadata(&rec.part_path).map_or(0, |m| m.len());
            check_disk_space_for_file(&rec.save_dir, total_size, existing_len)?;
        }

        rec.status = DownloadStatus::Downloading;
        rec.error_message = None;
        rec.updated_at = Utc::now();
        self.store.upsert_download(rec)?;
        self.emit_state(rec);

        let per_dl_limiter = Arc::new(SpeedLimiter::new(rec.speed_limit_bps));
        let is_low_speed_throttled = {
            let effective_cap = match (cfg.global_speed_limit_bps, rec.speed_limit_bps) {
                (Some(g), Some(p)) => Some(g.min(p)),
                (Some(g), None) => Some(g),
                (None, Some(p)) => Some(p),
                (None, None) => None,
            };
            effective_cap.is_some_and(|cap| cap < 16_384 * (rec.max_connections.max(1) as u64))
        };

        // Execute transfer; if a temporary resolved hoster token expires mid-transfer (403/410),
        // automatically re-resolve a fresh direct URL from the landing page once and resume cleanly!
        for attempt in 0..2 {
            let current_segments = if attempt == 0 {
                saved_segments.clone()
            } else {
                self.store.load_segments(&rec.id)?
            };

            let transfer_res = if rec.supports_range {
                if let Some(total_size) = rec.total_size.filter(|&s| s > 0) {
                    self.run_segmented_download(
                        rec,
                        total_size,
                        current_segments,
                        Arc::clone(&per_dl_limiter),
                        ctrl_rx.clone(),
                        &cfg,
                        is_low_speed_throttled,
                    )
                    .await
                } else {
                    self.run_single_stream_download(
                        rec,
                        Arc::clone(&per_dl_limiter),
                        ctrl_rx.clone(),
                        &cfg,
                        is_low_speed_throttled,
                    )
                    .await
                }
            } else {
                self.run_single_stream_download(
                    rec,
                    Arc::clone(&per_dl_limiter),
                    ctrl_rx.clone(),
                    &cfg,
                    is_low_speed_throttled,
                )
                .await
            };

            match transfer_res {
                Ok(()) => break,
                Err(VayulynError::RangeNotSupported) => {
                    // Server lied about Accept-Ranges or ignored Range header mid-transfer:
                    // transparently downgrade to single-stream and clean old segment checkpoints!
                    rec.supports_range = false;
                    rec.downloaded_bytes = 0;
                    let _ = self.store.save_segments(&rec.id, &[], 0);
                    self.store.upsert_download(rec)?;
                    self.run_single_stream_download(
                        rec,
                        Arc::clone(&per_dl_limiter),
                        ctrl_rx.clone(),
                        &cfg,
                        is_low_speed_throttled,
                    )
                    .await?;
                    break;
                }
                Err(VayulynError::LinkExpired { .. })
                    if attempt == 0 && (rec.url != rec.final_url || rec.url.contains('#')) =>
                {
                    let fresh_headers = self.headers_for_url(&rec.url, &rec.headers);
                    if let Ok(fresh) =
                        resolve_direct_download(&client, &rec.url, &fresh_headers).await
                    {
                        rec.final_url = fresh.direct_url;
                        for (k, v) in fresh.extra_headers {
                            rec.headers.insert(k, v);
                        }
                        self.store.upsert_download(rec)?;
                        continue;
                    }
                    return Err(VayulynError::LinkExpired {
                        status: 403,
                        url: rec.final_url.clone(),
                    });
                }
                Err(err) => return Err(err),
            }
        }

        // Pre-finalize exact byte-count integrity check (never finalize a silently truncated file).
        if let Some(expected) = rec.total_size.filter(|&s| s > 0) {
            let actual = std::fs::metadata(&rec.part_path).map_or(0, |m| m.len());
            if actual != expected {
                return Err(VayulynError::TruncatedFile { expected, actual });
            }
        }

        // Verify optional checksum before atomic finalization.
        if let Some(expected) = rec.expected_checksum.clone() {
            rec.status = DownloadStatus::Verifying;
            rec.updated_at = Utc::now();
            self.store.upsert_download(rec)?;
            self.emit_state(rec);

            let verified = verify_file_checksum(&rec.part_path, &expected).await?;
            rec.verified_checksum = Some(verified);
        }

        // Re-read latest save_dir / filename / final_path from SQLite in case the user edited
        // them inside the Multi-Popup Intercept Dialog while pre-downloading!
        if let Ok(Some(latest)) = self.store.get_download(&rec.id) {
            rec.save_dir = latest.save_dir;
            rec.filename = latest.filename;
            rec.final_path = latest.final_path;
        }

        if dup_policy == DuplicatePolicy::Overwrite && rec.final_path.exists() {
            let _ = std::fs::remove_file(&rec.final_path);
        }

        // Atomically rename `.vayulyn.part` -> final destination path.
        let saved_path = finalize_part_file(rec.part_path.clone(), rec.final_path.clone()).await?;
        rec.final_path.clone_from(&saved_path);
        rec.status = DownloadStatus::Completed;
        rec.error_message = None;
        rec.updated_at = Utc::now();
        self.store.upsert_download(rec)?;

        let _ = self.events_tx.send(DownloadEvent::Completed {
            download_id: rec.id.clone(),
            final_path: saved_path,
            verified_checksum: rec.verified_checksum.clone(),
        });
        Ok(())
    }

    #[allow(clippy::too_many_lines, clippy::too_many_arguments)]
    async fn run_segmented_download(
        &self,
        rec: &mut DownloadRecord,
        total_size: u64,
        saved_segments: Vec<Segment>,
        per_dl_limiter: Arc<SpeedLimiter>,
        ctrl_rx: watch::Receiver<ControlSignal>,
        cfg: &EngineConfig,
        is_low_speed_throttled: bool,
    ) -> Result<()> {
        let client = self.data_http_client();
        let preallocate = !rec.part_path.exists();
        let part_path_open = rec.part_path.clone();
        // Run large NTFS pre-allocation on the blocking pool so async workers never stall.
        let writer = tokio::task::spawn_blocking(move || {
            PartFileWriter::open(&part_path_open, Some(total_size), preallocate)
        })
        .await
        .map_err(|e| VayulynError::Io(std::io::Error::other(e)))??;

        let planner = if !saved_segments.is_empty() && !preallocate {
            SegmentPlanner::from_saved(total_size, cfg.min_split_bytes, saved_segments)
        } else {
            SegmentPlanner::new(total_size, cfg.min_split_bytes)
        }
        .ok_or_else(|| VayulynError::Io(std::io::Error::other("empty segment planner")))?;

        let planner = Arc::new(Mutex::new(planner));
        let max_conns = rec.max_connections.max(1);
        // Start directly at requested concurrency (IDM-grade ramp-up); AIMD still
        // halves concurrency immediately on HTTP 429/503 backpressure.
        let aimd = Arc::new(AimdController::new(max_conns, max_conns));
        let bytes_since_tick = Arc::new(AtomicU64::new(0));
        let retry_counter = Arc::new(AtomicU32::new(0));
        let base_headers = Arc::new(build_header_map(
            &self.headers_for_url(&rec.url, &rec.headers),
        ));
        let url = Arc::new(rec.final_url.clone());
        let expects_html = expects_html_file(&rec.filename);

        let mut workers: JoinSet<std::result::Result<u32, (u32, VayulynError)>> = JoinSet::new();
        let session_started = Instant::now();
        let initial_downloaded = { planner.lock().await.total_downloaded() };
        let mut peak_speed_bps = 0u64;
        let mut last_tick = Instant::now();
        let mut last_checkpoint = Instant::now();
        let mut speed_window: VecDeque<(Instant, u64)> = VecDeque::with_capacity(16);
        let mut fatal_error: Option<VayulynError> = None;

        loop {
            let signal = *ctrl_rx.borrow();
            if signal != ControlSignal::Run {
                workers.abort_all();
                while workers.join_next().await.is_some() {}
                let mut guard = planner.lock().await;
                let active_ids: Vec<u32> = guard
                    .segments()
                    .iter()
                    .filter(|s| s.status == crate::segment::SegmentStatus::Active)
                    .map(|s| s.id)
                    .collect();
                for id in active_ids {
                    guard.release_segment(id);
                }
                let downloaded = guard.total_downloaded();
                self.store
                    .save_segments(&rec.id, guard.segments(), downloaded)?;
                rec.downloaded_bytes = downloaded;
                writer.sync_all().await?;
                return Err(if signal == ControlSignal::Pause {
                    VayulynError::Paused
                } else {
                    VayulynError::Cancelled
                });
            }

            // Spawn workers up to AIMD concurrency limit using Dynamic In-Half Bisection.
            let target_workers = aimd.allowed_connections();
            while workers.len() < target_workers {
                let maybe_seg = {
                    let mut guard = planner.lock().await;
                    if guard.is_complete() {
                        None
                    } else {
                        guard.claim_or_split()
                    }
                };

                let Some(seg) = maybe_seg else {
                    break;
                };

                let ctx = SegmentWorkerCtx {
                    client: client.clone(),
                    url: Arc::clone(&url),
                    headers: Arc::clone(&base_headers),
                    planner: Arc::clone(&planner),
                    writer: writer.clone(),
                    global_limiter: Arc::clone(&self.global_limiter),
                    per_dl_limiter: Arc::clone(&per_dl_limiter),
                    aimd: Arc::clone(&aimd),
                    bytes_counter: Arc::clone(&bytes_since_tick),
                    retry_counter: Arc::clone(&retry_counter),
                    ctrl_rx: ctrl_rx.clone(),
                    max_retries: cfg.max_retries_per_segment,
                    read_timeout_secs: cfg.read_timeout_secs.max(1),
                    is_low_speed_throttled,
                    expects_html,
                };

                workers.spawn(async move {
                    match run_segment_worker(ctx, seg.id).await {
                        Ok(()) => Ok(seg.id),
                        Err(err) => Err((seg.id, err)),
                    }
                });
            }

            // Check completion when no workers remain.
            if workers.is_empty() {
                let guard = planner.lock().await;
                if guard.is_complete() {
                    let downloaded = guard.total_downloaded();
                    self.store
                        .save_segments(&rec.id, guard.segments(), downloaded)?;
                    rec.downloaded_bytes = downloaded;
                    break;
                }
                if let Some(err) = fatal_error.take() {
                    let downloaded = guard.total_downloaded();
                    self.store
                        .save_segments(&rec.id, guard.segments(), downloaded)?;
                    rec.downloaded_bytes = downloaded;
                    return Err(err);
                }
            }

            // Wait for either the next worker completion or a periodic progress/checkpoint tick.
            tokio::select! {
                Some(joined) = workers.join_next() => {
                    match joined {
                        Ok(Ok(_seg_id)) => {
                            aimd.on_success();
                        }
                        Ok(Err((seg_id, err))) => {
                            {
                                let mut guard = planner.lock().await;
                                guard.release_segment(seg_id);
                            }
                            if matches!(err, VayulynError::Paused | VayulynError::Cancelled) {
                                // Handled cleanly at top of loop.
                            } else {
                                fatal_error = Some(err);
                                workers.abort_all();
                                while workers.join_next().await.is_some() {}
                                let guard = planner.lock().await;
                                let downloaded = guard.total_downloaded();
                                self.store.save_segments(&rec.id, guard.segments(), downloaded)?;
                                rec.downloaded_bytes = downloaded;
                                return Err(fatal_error.take().unwrap_or(VayulynError::Cancelled));
                            }
                        }
                        Err(join_err) => {
                            if !join_err.is_cancelled() {
                                return Err(VayulynError::Io(std::io::Error::other(join_err)));
                            }
                        }
                    }
                }
                () = tokio::time::sleep(Duration::from_millis(200)) => {}
            }

            // Emit live smoothed progress & periodic SQLite WAL checkpoints.
            if last_tick.elapsed() >= Duration::from_millis(250) {
                let now = Instant::now();
                let elapsed_ms = last_tick.elapsed().as_millis().max(1);
                let delta_bytes = bytes_since_tick.swap(0, Ordering::Relaxed);
                #[allow(clippy::cast_possible_truncation)]
                let raw_speed_bps = ((u128::from(delta_bytes) * 1000) / elapsed_ms) as u64;
                last_tick = now;

                // Rolling 1.5s window eliminates fake 0 B/s spikes between disk flushes.
                speed_window.push_back((now, delta_bytes));
                while let Some((ts, _)) = speed_window.front() {
                    if now.duration_since(*ts) > Duration::from_millis(1500)
                        && speed_window.len() > 2
                    {
                        speed_window.pop_front();
                    } else {
                        break;
                    }
                }
                let win_bytes: u64 = speed_window.iter().map(|(_, b)| *b).sum();
                let win_span_ms = speed_window.front().map_or(elapsed_ms, |(ts, _)| {
                    now.duration_since(*ts).as_millis().max(250)
                });
                #[allow(clippy::cast_possible_truncation)]
                let speed_bps = ((u128::from(win_bytes) * 1000) / win_span_ms) as u64;

                let (downloaded, segments_snapshot, active_conns) = {
                    let guard = planner.lock().await;
                    (
                        guard.total_downloaded(),
                        guard.segments().to_vec(),
                        guard.active_count(),
                    )
                };

                let eta_secs = total_size.saturating_sub(downloaded).checked_div(speed_bps);
                peak_speed_bps = peak_speed_bps.max(speed_bps);
                let elapsed_secs = session_started.elapsed().as_secs();
                let session_bytes = downloaded.saturating_sub(initial_downloaded);
                let avg_speed_bps = session_bytes
                    .checked_div(elapsed_secs.max(1))
                    .unwrap_or(speed_bps);
                let retries_now = retry_counter.load(Ordering::Relaxed);

                let _ = self
                    .events_tx
                    .send(DownloadEvent::Progress(DownloadProgress {
                        download_id: rec.id.clone(),
                        downloaded_bytes: downloaded,
                        total_size: Some(total_size),
                        speed_bps,
                        raw_speed_bps,
                        avg_speed_bps,
                        peak_speed_bps,
                        elapsed_secs,
                        retry_count: retries_now,
                        eta_secs,
                        active_connections: active_conns,
                        segments: segments_snapshot.clone(),
                    }));

                if last_checkpoint.elapsed() >= Duration::from_secs(2) {
                    let store_bg = self.store.clone();
                    let id_bg = rec.id.clone();
                    let segs_bg = segments_snapshot;
                    let _ = tokio::task::spawn_blocking(move || {
                        store_bg.save_segments(&id_bg, &segs_bg, downloaded)
                    })
                    .await;
                    rec.downloaded_bytes = downloaded;
                    last_checkpoint = Instant::now();
                }
            }
        }

        writer.sync_all().await?;
        Ok(())
    }

    #[allow(clippy::too_many_lines, clippy::too_many_arguments)]
    async fn run_single_stream_download(
        &self,
        rec: &mut DownloadRecord,
        per_dl_limiter: Arc<SpeedLimiter>,
        ctrl_rx: watch::Receiver<ControlSignal>,
        cfg: &EngineConfig,
        is_low_speed_throttled: bool,
    ) -> Result<()> {
        let client = self.http_client();
        let headers = build_header_map(&self.headers_for_url(&rec.url, &rec.headers));
        let expects_html = expects_html_file(&rec.filename);
        let max_attempts = cfg.max_retries_per_segment.max(1);
        let stall_timeout = Duration::from_secs(cfg.read_timeout_secs.max(1));
        let trickle_window = Duration::from_secs(cfg.read_timeout_secs.max(10));

        for attempt in 0..=max_attempts {
            if *ctrl_rx.borrow() == ControlSignal::Pause {
                return Err(VayulynError::Paused);
            }
            if *ctrl_rx.borrow() == ControlSignal::Cancel {
                return Err(VayulynError::Cancelled);
            }

            let writer = PartFileWriter::open(&rec.part_path, None, false)?;
            writer.set_len(0).await?;

            let resp_res = client
                .get(&rec.final_url)
                .headers(headers.clone())
                .send()
                .await;

            let resp = match resp_res {
                Ok(r) => r,
                Err(err) => {
                    if attempt == max_attempts {
                        return Err(VayulynError::RetriesExhausted {
                            attempts: attempt + 1,
                            last_error: err.to_string(),
                        });
                    }
                    tokio::time::sleep(backoff_duration(attempt, None)).await;
                    continue;
                }
            };

            let status = resp.status();
            if status == StatusCode::UNAUTHORIZED
                || status == StatusCode::FORBIDDEN
                || status == StatusCode::GONE
            {
                return Err(VayulynError::LinkExpired {
                    status: status.as_u16(),
                    url: rec.final_url.clone(),
                });
            }

            if status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
                if attempt == max_attempts {
                    return Err(VayulynError::HttpStatus {
                        status: status.as_u16(),
                        url: rec.final_url.clone(),
                    });
                }
                let retry_after = parse_retry_after(&resp);
                tokio::time::sleep(backoff_duration(attempt, retry_after)).await;
                continue;
            }

            if !status.is_success() {
                return Err(VayulynError::HttpStatus {
                    status: status.as_u16(),
                    url: rec.final_url.clone(),
                });
            }

            let resp_ct = resp
                .headers()
                .get(CONTENT_TYPE)
                .and_then(|v| v.to_str().ok());
            if !expects_html && is_html_content_type(resp_ct) {
                return Err(VayulynError::UnexpectedHtmlResponse {
                    url: rec.final_url.clone(),
                });
            }

            let mut stream = resp.bytes_stream();
            let mut offset = 0u64;
            let session_started = Instant::now();
            let mut peak_speed_bps = 0u64;
            let mut last_tick = Instant::now();
            let mut window_bytes = 0u64;
            let mut stall_window_start = Instant::now();
            let mut stall_window_bytes = 0u64;
            let mut stream_err: Option<String> = None;

            loop {
                if *ctrl_rx.borrow() == ControlSignal::Pause {
                    return Err(VayulynError::Paused);
                }
                if *ctrl_rx.borrow() == ControlSignal::Cancel {
                    return Err(VayulynError::Cancelled);
                }

                let next_chunk = tokio::time::timeout(stall_timeout, stream.next()).await;
                let Ok(opt_chunk) = next_chunk else {
                    stream_err = Some(format!(
                        "connection stalled (no data for {}s)",
                        stall_timeout.as_secs()
                    ));
                    break;
                };
                let Some(chunk_res) = opt_chunk else {
                    break;
                };

                let chunk = match chunk_res {
                    Ok(c) => c,
                    Err(err) => {
                        stream_err = Some(err.to_string());
                        break;
                    }
                };

                self.global_limiter.acquire(chunk.len()).await;
                per_dl_limiter.acquire(chunk.len()).await;

                let len = chunk.len() as u64;
                writer.write_all_at(offset, chunk.to_vec()).await?;
                offset += len;
                window_bytes += len;
                stall_window_bytes += len;

                if !is_low_speed_throttled && stall_window_start.elapsed() >= trickle_window {
                    let secs = stall_window_start.elapsed().as_secs().max(1);
                    if stall_window_bytes / secs < 1024 {
                        stream_err = Some(format!(
                            "connection stalled (average speed < 1 KiB/s over {secs}s)"
                        ));
                        break;
                    }
                    stall_window_start = Instant::now();
                    stall_window_bytes = 0;
                }

                if last_tick.elapsed() >= Duration::from_millis(250) {
                    let elapsed_ms = last_tick.elapsed().as_millis().max(1);
                    #[allow(clippy::cast_possible_truncation)]
                    let speed_bps = ((u128::from(window_bytes) * 1000) / elapsed_ms) as u64;
                    window_bytes = 0;
                    last_tick = Instant::now();

                    peak_speed_bps = peak_speed_bps.max(speed_bps);
                    let elapsed_secs = session_started.elapsed().as_secs();
                    let avg_speed_bps =
                        offset.checked_div(elapsed_secs.max(1)).unwrap_or(speed_bps);
                    let _ = self
                        .events_tx
                        .send(DownloadEvent::Progress(DownloadProgress {
                            download_id: rec.id.clone(),
                            downloaded_bytes: offset,
                            total_size: rec.total_size,
                            speed_bps,
                            raw_speed_bps: speed_bps,
                            avg_speed_bps,
                            peak_speed_bps,
                            elapsed_secs,
                            retry_count: attempt,
                            eta_secs: rec
                                .total_size
                                .and_then(|t| t.saturating_sub(offset).checked_div(speed_bps)),
                            active_connections: 1,
                            segments: Vec::new(),
                        }));
                }
            }

            if let Some(err_msg) = stream_err {
                if attempt == max_attempts {
                    return Err(VayulynError::RetriesExhausted {
                        attempts: attempt + 1,
                        last_error: err_msg,
                    });
                }
                tokio::time::sleep(backoff_duration(attempt, None)).await;
                continue;
            }

            writer.sync_all().await?;
            rec.downloaded_bytes = offset;
            if rec.total_size.is_none() {
                rec.total_size = Some(offset);
            }
            return Ok(());
        }

        Err(VayulynError::RetriesExhausted {
            attempts: max_attempts,
            last_error: "single stream download failed".to_string(),
        })
    }

    fn emit_state(&self, rec: &DownloadRecord) {
        let _ = self.events_tx.send(DownloadEvent::StateChanged {
            download_id: rec.id.clone(),
            status: rec.status,
            error_message: rec.error_message.clone(),
        });
    }
}

struct SegmentWorkerCtx {
    client: Client,
    url: Arc<String>,
    headers: Arc<reqwest::header::HeaderMap>,
    planner: Arc<Mutex<SegmentPlanner>>,
    writer: PartFileWriter,
    global_limiter: Arc<SpeedLimiter>,
    per_dl_limiter: Arc<SpeedLimiter>,
    aimd: Arc<AimdController>,
    bytes_counter: Arc<AtomicU64>,
    retry_counter: Arc<AtomicU32>,
    ctrl_rx: watch::Receiver<ControlSignal>,
    max_retries: u32,
    read_timeout_secs: u64,
    is_low_speed_throttled: bool,
    expects_html: bool,
}

/// 128 KiB coalescing buffer (flushed at least every 500ms) keeps progress smooth
/// while still drastically reducing OS write syscalls.
const WRITE_COALESCE_BYTES: usize = 128 * 1024;
const MAX_COALESCE_AGE: Duration = Duration::from_millis(500);

#[allow(clippy::too_many_lines)]
async fn run_segment_worker(ctx: SegmentWorkerCtx, segment_id: u32) -> Result<()> {
    let mut attempt = 0u32;

    loop {
        if *ctx.ctrl_rx.borrow() == ControlSignal::Pause {
            return Err(VayulynError::Paused);
        }
        if *ctx.ctrl_rx.borrow() == ControlSignal::Cancel {
            return Err(VayulynError::Cancelled);
        }

        let range_bounds = {
            let guard = ctx.planner.lock().await;
            let Some(seg) = guard.get(segment_id) else {
                return Ok(());
            };
            if seg.remaining_bytes() == 0 {
                return Ok(());
            }
            (seg.current_offset(), seg.end)
        };

        let mut req_headers = (*ctx.headers).clone();
        let range_val = format!("bytes={}-{}", range_bounds.0, range_bounds.1);
        if let Ok(hv) = HeaderValue::from_str(&range_val) {
            req_headers.insert(RANGE, hv);
        }

        let resp_res = ctx
            .client
            .get(ctx.url.as_str())
            .headers(req_headers)
            .send()
            .await;

        let resp = match resp_res {
            Ok(r) => r,
            Err(err) => {
                attempt += 1;
                if attempt > ctx.max_retries {
                    return Err(VayulynError::RetriesExhausted {
                        attempts: attempt,
                        last_error: err.to_string(),
                    });
                }
                tokio::time::sleep(backoff_duration(attempt, None)).await;
                continue;
            }
        };

        let status = resp.status();
        if status == StatusCode::UNAUTHORIZED
            || status == StatusCode::FORBIDDEN
            || status == StatusCode::GONE
        {
            return Err(VayulynError::LinkExpired {
                status: status.as_u16(),
                url: (*ctx.url).clone(),
            });
        }

        if status == StatusCode::TOO_MANY_REQUESTS || status == StatusCode::SERVICE_UNAVAILABLE {
            ctx.aimd.on_rate_limit();
            attempt += 1;
            if attempt > ctx.max_retries {
                return Err(VayulynError::HttpStatus {
                    status: status.as_u16(),
                    url: (*ctx.url).clone(),
                });
            }
            let retry_after = parse_retry_after(&resp);
            tokio::time::sleep(backoff_duration(attempt, retry_after)).await;
            continue;
        }

        if status.is_server_error() {
            attempt += 1;
            if attempt > ctx.max_retries {
                return Err(VayulynError::HttpStatus {
                    status: status.as_u16(),
                    url: (*ctx.url).clone(),
                });
            }
            tokio::time::sleep(backoff_duration(attempt, None)).await;
            continue;
        }

        if status == StatusCode::OK && range_bounds.0 > 0 {
            return Err(VayulynError::RangeNotSupported);
        }

        if status != StatusCode::PARTIAL_CONTENT && status != StatusCode::OK {
            return Err(VayulynError::HttpStatus {
                status: status.as_u16(),
                url: (*ctx.url).clone(),
            });
        }

        if status == StatusCode::PARTIAL_CONTENT {
            if let Some(cr) = resp
                .headers()
                .get(CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
            {
                if let Some(actual_start) = parse_content_range_start(cr) {
                    if actual_start != range_bounds.0 {
                        return Err(VayulynError::RangeNotSupported);
                    }
                }
            }
        }

        let resp_ct = resp
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok());
        if !ctx.expects_html && is_html_content_type(resp_ct) {
            return Err(VayulynError::UnexpectedHtmlResponse {
                url: (*ctx.url).clone(),
            });
        }

        let mut stream = resp.bytes_stream();
        let mut transient_err: Option<String> = None;
        let mut write_buf: Vec<u8> = Vec::with_capacity(WRITE_COALESCE_BYTES + 64 * 1024);
        let stall_timeout = Duration::from_secs(ctx.read_timeout_secs.max(1));
        let trickle_window = Duration::from_secs(ctx.read_timeout_secs.max(10));
        let mut stall_window_start = Instant::now();
        let mut stall_window_bytes = 0u64;
        let mut last_flush = Instant::now();

        loop {
            if *ctx.ctrl_rx.borrow() != ControlSignal::Run {
                // Flush any buffered bytes cleanly before pausing so zero downloaded data is wasted.
                if !write_buf.is_empty() {
                    let _ = flush_coalesced_buffer(&ctx, segment_id, &mut write_buf).await;
                }
                return Err(if *ctx.ctrl_rx.borrow() == ControlSignal::Pause {
                    VayulynError::Paused
                } else {
                    VayulynError::Cancelled
                });
            }

            let next_chunk = tokio::time::timeout(stall_timeout, stream.next()).await;
            let Ok(opt_chunk) = next_chunk else {
                transient_err = Some(format!(
                    "connection stalled (no data for {}s)",
                    stall_timeout.as_secs()
                ));
                break;
            };
            let Some(chunk_res) = opt_chunk else {
                break;
            };

            let chunk = match chunk_res {
                Ok(c) => c,
                Err(err) => {
                    transient_err = Some(err.to_string());
                    break;
                }
            };

            if chunk.is_empty() {
                continue;
            }

            ctx.global_limiter.acquire(chunk.len()).await;
            ctx.per_dl_limiter.acquire(chunk.len()).await;
            let chunk_len_u64 = chunk.len() as u64;
            // Meter bytes right on network arrival so speed graphs stay silky-smooth.
            ctx.bytes_counter
                .fetch_add(chunk_len_u64, Ordering::Relaxed);
            write_buf.extend_from_slice(&chunk);
            stall_window_bytes += chunk_len_u64;

            if !ctx.is_low_speed_throttled && stall_window_start.elapsed() >= trickle_window {
                let secs = stall_window_start.elapsed().as_secs().max(1);
                if stall_window_bytes / secs < 1024 {
                    transient_err = Some(format!(
                        "connection stalled (average speed < 1 KiB/s over {secs}s)"
                    ));
                    break;
                }
                stall_window_start = Instant::now();
                stall_window_bytes = 0;
            }

            // Flush when buffer hits 128 KiB, age exceeds 500ms, or remainder of segment fits.
            let should_flush = if write_buf.len() >= WRITE_COALESCE_BYTES
                || last_flush.elapsed() >= MAX_COALESCE_AGE
            {
                true
            } else {
                let guard = ctx.planner.lock().await;
                guard
                    .get(segment_id)
                    .is_none_or(|s| (write_buf.len() as u64) >= s.remaining_unreserved())
            };

            if should_flush {
                let completed = flush_coalesced_buffer(&ctx, segment_id, &mut write_buf).await?;
                last_flush = Instant::now();
                attempt = 0;
                if completed {
                    return Ok(());
                }
            }
        }

        // Flush any trailing bytes left in the coalescing buffer before EOF/retry check.
        if !write_buf.is_empty() {
            let completed = flush_coalesced_buffer(&ctx, segment_id, &mut write_buf).await?;
            if completed {
                return Ok(());
            }
        }

        // Check if segment is complete; if stream ended early (mid-stream drop), retry!
        let remaining = {
            let guard = ctx.planner.lock().await;
            guard.get(segment_id).map_or(0, Segment::remaining_bytes)
        };

        if remaining == 0 {
            return Ok(());
        }

        attempt += 1;
        ctx.retry_counter.fetch_add(1, Ordering::Relaxed);
        if attempt > ctx.max_retries {
            return Err(VayulynError::RetriesExhausted {
                attempts: attempt,
                last_error: transient_err
                    .unwrap_or_else(|| format!("premature EOF with {remaining} bytes remaining")),
            });
        }

        tokio::time::sleep(backoff_duration(attempt, None)).await;
    }
}

/// Atomically reserves the exact unreserved byte range, writes the coalesced buffer
/// in one OS write call, and returns `true` when the segment is complete.
async fn flush_coalesced_buffer(
    ctx: &SegmentWorkerCtx,
    segment_id: u32,
    write_buf: &mut Vec<u8>,
) -> Result<bool> {
    let data_to_flush = std::mem::take(write_buf);
    if data_to_flush.is_empty() {
        return Ok(false);
    }

    let reservation = {
        let mut guard = ctx.planner.lock().await;
        guard.reserve_write(segment_id, data_to_flush.len() as u64)
    };

    let Some((write_offset, take_u64)) = reservation else {
        // Another worker dynamically stole the remainder of this segment; we are done!
        return Ok(true);
    };

    #[allow(clippy::cast_possible_truncation)]
    let take = take_u64 as usize;
    let payload = if take == data_to_flush.len() {
        data_to_flush
    } else {
        data_to_flush[..take].to_vec()
    };

    match ctx.writer.write_all_at(write_offset, payload).await {
        Ok(()) => {
            let mut guard = ctx.planner.lock().await;
            guard.commit_write(segment_id, take_u64);
            Ok(guard
                .get(segment_id)
                .is_none_or(|s| s.remaining_bytes() == 0))
        }
        Err(io_err) => {
            let mut guard = ctx.planner.lock().await;
            guard.rollback_write(segment_id, take_u64);
            Err(io_err)
        }
    }
}

fn validate_resume_consistency(saved: &DownloadRecord, fresh: &ProbeMetadata) -> Result<()> {
    if let (Some(old_etag), Some(new_etag)) = (saved.etag.as_deref(), fresh.etag.as_deref()) {
        if old_etag != new_etag {
            return Err(VayulynError::RemoteFileChanged {
                expected: old_etag.to_string(),
                actual: new_etag.to_string(),
            });
        }
    } else if let (Some(old_lm), Some(new_lm)) = (
        saved.last_modified.as_deref(),
        fresh.last_modified.as_deref(),
    ) {
        if old_lm != new_lm {
            return Err(VayulynError::RemoteFileChanged {
                expected: old_lm.to_string(),
                actual: new_lm.to_string(),
            });
        }
    }

    if let (Some(old_size), Some(new_size)) = (saved.total_size, fresh.content_length) {
        if old_size != new_size {
            return Err(VayulynError::RemoteFileChanged {
                expected: format!("{old_size} bytes"),
                actual: format!("{new_size} bytes"),
            });
        }
    }

    Ok(())
}

fn parse_retry_after(resp: &reqwest::Response) -> Option<Duration> {
    resp.headers()
        .get(RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .map(|secs| Duration::from_secs(secs.min(10)))
}

fn backoff_duration(attempt: u32, server_hint: Option<Duration>) -> Duration {
    if let Some(hint) = server_hint {
        return hint;
    }
    let exp = 2u64.saturating_pow(attempt.min(6));
    let base_ms = (150u64.saturating_mul(exp)).min(8_000);
    // Deterministic lightweight jitter based on subsecond nanos.
    let jitter_ms = u64::from(Utc::now().timestamp_subsec_millis() % 120);
    Duration::from_millis(base_ms + jitter_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_background_outside_tokio_runtime_returns_error_without_panicking() {
        let dir = std::env::temp_dir().join(format!("vayulyn-unit-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let cfg = EngineConfig {
            default_download_dir: dir.clone(),
            database_path: dir.join("state.sqlite"),
            ..EngineConfig::default()
        };
        let engine = DownloadEngine::new(cfg).expect("init engine");
        let id = Uuid::new_v4().to_string();
        let now = Utc::now();
        let part_path = dir.join("sample.bin.vayulyn.part");
        let final_path = dir.join("sample.bin");
        let rec = DownloadRecord {
            id: id.clone(),
            url: "https://example.invalid/sample.bin".to_string(),
            final_url: "https://example.invalid/sample.bin".to_string(),
            referrer_page_url: None,
            save_dir: dir.clone(),
            filename: "sample.bin".to_string(),
            part_path,
            final_path,
            total_size: Some(1024),
            downloaded_bytes: 0,
            supports_range: true,
            etag: None,
            last_modified: None,
            content_type: Some("application/octet-stream".to_string()),
            status: DownloadStatus::Queued,
            error_message: None,
            headers: BTreeMap::new(),
            max_connections: 1,
            speed_limit_bps: None,
            expected_checksum: None,
            verified_checksum: None,
            created_at: now,
            updated_at: now,
        };
        engine
            .upsert_external_record(&rec)
            .expect("insert dummy record");

        let res = std::thread::spawn(move || engine.start_background(&id))
            .join()
            .expect("plain OS thread must not panic when calling start_background");

        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            matches!(res, Err(VayulynError::Io(_))),
            "expected Err(VayulynError::Io(_)), got: {res:?}"
        );
    }
}
