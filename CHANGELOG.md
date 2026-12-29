# Changelog

All notable changes to **Vayulyn** will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.11.1] - 2026-12-29

### Fixed (Resume / Start Crash Hotfix & Strict FIFO Resume Order)
- **Eliminated Instant Crash on Play / Resume Buttons (`engine.rs`, `lib.rs`):**
  - Root cause: release builds use `panic = "abort"`, and 5 synchronous Tauri command / tray handlers (`start_all_queued`, `resume_download`, `retry_all_failed`, `resume_downloads_bulk`, and tray `"resume_all"`) invoked `DownloadEngine::start_background()`, which called `tokio::spawn` outside a Tokio runtime context.
  - Converted all 4 Tauri commands to `async fn`, wrapped System Tray `"resume_all"` in `tauri::async_runtime::spawn(async move { ... })`, and guarded `DownloadEngine::start_background()` with `tokio::runtime::Handle::try_current()` **before** claiming a FIFO ticket so it returns a clean error instead of ever panicking or leaking a queue ticket.
  - Added regression test `start_background_outside_tokio_runtime_returns_error_without_panicking`.
- **Chronological FIFO Resume Order & Clear UI Feedback (`lib.rs`, `App.tsx`):**
  - Reversed newest-first DB ordering when resuming batches in `start_all_queued`, `retry_all_failed`, and tray `"resume_all"`, and cleared stale `auto_retry_counts` on manual resume.
  - Added toast feedback when no queued/paused items exist and `.catch(...)` error notifications on all Resume / Scheduler UI triggers.

## [0.11.0] - 2026-12-29

### Added & Fixed (3-Tier Anti-Slop + CollectiveBrain Skills, Strict FIFO Queue, HTTP/1.1 Zero-Stall Engine, Multi-Popup Pre-Download & Dual Directories)
- **3-Tier Skill Architecture & Anti-Slop Foundation (`DESIGN.md`, `.agents/`):**
  - Integrated `miqdadbadjuber/anti-slop` (`DESIGN.md` + Tier-1 `.agents/rules/anti-slop.md`) and 6 progressive-disclosure Tier-2 skills modeled after `collectivebrain.de/en/skills` categories (`antislop-ui`, `antislop-code`, `rust-async-engine`, `telemetry-charts-ux`, `idm-parity-product`, `ultra-hardtest-qa`), plus Tier-3 Wave Activation Matrix (`.agents/SKILL_MATRIX.md`) keeping idle context minimal.
- **Fixed Skipped Batch Parts (`part01,02,03` -> `part06`) via Strict FIFO `ConcurrencyGate` (`engine.rs`):**
  - Replaced unordered `tokio::sync::Notify` wakeup with a synchronous `VecDeque<(seq, oneshot::Sender<()>)>` ticket assigned **before** `tokio::spawn` and persisted sequentially in `add_batch_downloads_pro` — guaranteeing exact FIFO execution order (`01,02,03 -> 04 -> 05 -> 06`).
- **Fixed `0 B/s` Drops, Sawtooth Graph & 95% Tail Slowdowns (`engine.rs`, `config.rs`):**
  - Added dedicated `.http1_only()` segmented data client (`prefer_http1_for_segments = true`) so every parallel worker owns an independent TCP congestion window (eliminating HTTP/2 Head-of-Line blocking).
  - Moved byte metering straight to network chunk arrival + rolling **1.5s sliding-window smoother** (with `raw_speed_bps` overlay and `retry_count` tracking).
  - Moved large NTFS `PartFileWriter::open` pre-allocation into `tokio::task::spawn_blocking`, lowered write coalescing to `128 KiB` with `500ms` max flush age, and relaxed SQLite WAL checkpoints to `2s`.
- **Dual Final & Temporary Directories (`D:\Downloads` Default on Windows):**
  - Added `default_download_dir` and `temp_download_dir` (auto-defaulting to `D:\Downloads` and `D:\Downloads\.vayulyn-temp` when `D:\Downloads` exists) + native silent Windows Folder Picker (`browse_folder` via PowerShell `-Sta`).
- **Multi-Popup Pre-Download Intercept Dock (`InterceptQueueModal.tsx`, `companion.rs`, `lib.rs`):**
  - Multiple browser-intercepted downloads (`part1`, `part2`, `part3`...) now stack simultaneously instead of overwriting each other, begin **pre-downloading immediately** into temp storage (`pre_download_on_dialog = true`), and support per-item edits or **Start All / Queue All Later / Cancel All**.
- **IDM-Surpassing Multi-Select, Context Menu, Real-Time Charts & 5-Tab Settings:**
  - Upgraded `SpeedSparkline` with continuous **500ms global throughput sampling**, **All Active vs Selected** toggle, dual-line smoothed+raw series, live Y-axis scale, **Stability %**, and retry/connection badges.
  - Added header Select-All + row checkboxes, `Ctrl+Click`, `Shift+Click`, `Ctrl+A`, Quick-Select menu, Bulk Action Bar (clearly separating *Remove History Only* vs *Delete With Files*), right-click row Context Menu, `redownload_item`, plain-language **Error Diagnostics Card** (`errorDiagnostics.ts`), and organized 5-tab **SettingsModal** with **Per-Host Connection Exceptions**.

## [0.10.0] - 2026-12-29

### Added (Field-Ready Browser Session Bridge, Polite Batch Verification & Deep Transfer Hardening)
- **User-Assisted Browser Session Sync (`engine.rs`, `companion.rs`, `apps/browser-extension/`):**
  - Added per-domain `DomainSession` registry (`Cookie`, `User-Agent`, `Referer`, `Authorization`) persisted in `%LOCALAPPDATA%\Vayulyn\sessions.json` with automatic subdomain inheritance (`dl1.host.co` inherits `host.co`).
  - Added `POST /api/v1/session` companion endpoint + **Sync Site Session (Cookies)** button & right-click menu item in the Vayulyn MV3 browser extension (plus automatic session refresh during page/selection/video grabs and intercepted downloads).
  - Never bypasses CAPTCHAs — lets the user verify 1 link in their own browser, sync their legitimate session in 1 click, and immediately Re-Verify/Resume the entire batch.
- **Polite Per-Host Batch Verification & CAPTCHA Circuit-Breaker (`batch.rs`):**
  - Limits concurrent verifications to `2` per remote host with a `300ms` stagger (loopback stays unthrottled) and 1 polite retry on `HTTP 429`.
  - Automatically trips a circuit-breaker after 3 consecutive CAPTCHA/Cloudflare responses on the same host, short-circuiting remaining links cleanly without flooding the host.
- **Mid-Download Field Corruption & Protocol Hardening (`engine.rs`, `error.rs`, `sanitizer.rs`):**
  - **Mid-Download HTML Guard:** Refuses to write `text/html` login/CAPTCHA/limit pages into binary `.vayulyn.part` files (`UnexpectedHtmlResponse`).
  - **Lying-Range Auto-Downgrade:** Automatically detects servers that advertise `Accept-Ranges: bytes` but reply `200 OK` (or mismatched `Content-Range` start byte) to ranged requests, cleans stale checkpoints, and downgrades transparently to single-stream download.
  - **Pre-Finalize Exact Byte Integrity:** Verifies final `.vayulyn.part` length equals expected `Content-Length` before atomic rename (`TruncatedFile`).
  - **Stale Socket Pool Flush:** Rebuilds the HTTP client connection pool automatically when network transitions from Offline → Online.
  - **Windows `MAX_PATH`-Safe Multi-Part Truncation:** Preserves compound archive suffixes (`.part01.rar`, `.part42.rar`, `.tar.zst`, `.7z.001`) while capping filename length at 140 chars.
- **Actionable Browser-Verify & Session UX (`AddDownloadModal.tsx`, `App.tsx`):**
  - Added **Browser Verification Assistant Banner** in Batch LinkGrabber with **Open in Browser**, **Re-Verify CAPTCHA Links**, clickable `CAPTCHA` row badges, and collapsible **Browser Session / Cookies** panel (live synced pills + manual Cookie/User-Agent input).
  - Added safe `open_url_in_browser` command (`validate_http_url` + `rundll32 url.dll,FileProtocolHandler`, immune to `cmd.exe` metacharacter injection) and 1-click **Open in Browser** buttons on `link_expired` / `CAPTCHA` / `403` queue rows.

## [0.9.2] - 2026-12-29

### Added (Absolute Resilience Pack, System Tray Lifecycle & Human-Error Protection)
- **System Tray Close Lifecycle & Single-Instance Guard (`apps/desktop/src-tauri/src/lib.rs`, `companion.rs`):**
  - Clicking **X** now minimizes Vayulyn cleanly to the **System Tray** by default (`close_to_tray = true`) so active downloads continue uninterrupted, with a live toast confirmation.
  - When `close_to_tray` is disabled and downloads are active, a **Safe Close Confirmation Dialog** lets you choose between *Minimize to Tray*, *Pause All & Quit Safely*, or *Cancel*.
  - Added single-instance focus via `POST /api/v1/focus` so launching Vayulyn while minimized to tray focuses the running window instead of spawning a second conflicting process.
  - Expanded System Tray menu with **Show Vayulyn**, **Resume All Queued**, **Pause All Active**, and **Quit Vayulyn (Safe Exit)**.
- **Network Auto-Reconnect Watcher & Windows Wake-Lock (`hooks.rs`, `error.rs`, `lib.rs`):**
  - Added `is_transient_error_message` classifier + `check_internet_connectivity` probe and a background reconnect watcher that automatically resumes failed transient network downloads once connectivity returns (up to configurable `max_auto_reconnect_cycles`).
  - Added 100% safe-Rust `WakeLockGuard` (`SetThreadExecutionState`) that keeps Windows awake while downloads are active (with idle grace release and live **Awake** indicator in sidebar).
- **Pre-Flight Disk Space Guard, Writable Check & Antivirus-Safe Finalize (`io.rs`, `engine.rs`):**
  - Added `query_disk_space`, `ensure_writable_directory`, and `check_disk_space_for_file` (with 16 MiB safety margin) preventing mid-transfer disk-full failures.
  - Added retry backoff in `finalize_part_file` for transient Windows Defender/antivirus sharing violations (OS errors `5`/`32`/`33`) and copy+remove fallback on cross-device moves (`EXDEV`).
  - Added live free-disk indicator & low-space warning in `AddDownloadModal` (Direct & Batch tabs).
- **Stall Watchdog, Self-Healing Resume & Hot-Reloadable Config (`engine.rs`, `config.rs`):**
  - Added per-segment and single-stream zero-byte timeout & zombie trickle watchdog (`< 1 KiB/s` window, safely bypassed when user sets a low speed cap).
  - Self-heals stale SQLite segment checkpoints when a `.vayulyn.part` file is deleted externally.
  - Added `validate_proxy_url` and atomic `DownloadEngine::update_runtime_config` so proxy, timeout, retry, concurrency, and speed limit changes hot-reload immediately without restarting.
  - Added `pause_all`, `retry_all_failed`, `find_active_duplicate`, and SQLite persistence for `yt-dlp` media jobs.
- **Human-Error Protection Guards (`App.tsx`, `AddDownloadModal.tsx`, `SettingsModal.tsx`):**
  - Added URL cleaner/validator, duplicate URL warning with explicit *Download Anyway* override, double-submit locks across all tabs, safe delete confirmation dialog (defaulting *Also delete file* to unchecked), offline & armed auto-shutdown banners with 1-click *Disarm Shutdown*, automatic shutdown disarm on app restart, and toolbar **Retry Failed (N)** button.

## [0.9.1] - 2026-12-29

### Fixed (Blank White Screen Crash & File-Hoster HTTP 403 Resolution)
- **Fixed Blank White Screen on `LinkExpired` Status (`crates/core/src/store.rs`, `apps/desktop/src/App.tsx`):** Changed `DownloadStatus` serde attribute from `rename_all = "lowercase"` (which emitted `"linkexpired"`) to `rename_all = "snake_case"` (emitting `"link_expired"`, matching `StatusBadge`, `types.ts`, and `i18n.ts`), and added a defensive fallback in `StatusBadge` + unit test for `LinkExpired` serialization.
- **Added React `ErrorBoundary` Recovery UI (`apps/desktop/src/main.tsx`):** Wrapped `<App />` in an error boundary that logs render exceptions to `vayulyn.log` and renders a clean recovery card with **Reload Interface** instead of a blank white screen.
- **Browser-Compatible Default `User-Agent` (`crates/core/src/config.rs`):** Updated default HTTP client `User-Agent` to a standard Chrome desktop signature so CDNs and file hosters do not immediately reject requests with HTTP `403`.
- **GET-First Landing-Page Resolution & Clear Cloudflare/CAPTCHA Reporting (`crates/core/src/probe.rs`, `crates/core/src/resolver.rs`):**
  - `probe_url` now falls through to plain `GET` when a `Range: bytes=0-0` request returns `403` (keeping immediate `LinkExpired` on `401`/`410`).
  - `resolve_direct_download` detects landing-page URLs (`#fragment` filename or extensionless ID paths) and fetches HTML directly via plain `GET` with `Accept` and `Accept-Language` headers before probing.
  - Added clear `PermissionDenied` reporting when a host returns a `403`/`503` Cloudflare/CAPTCHA verification gate so users can open it in a browser or via the Vayulyn Extension.

## [0.9.0] - 2026-12-29

### Added (JDownloader-Pro Multi-Part Hoster Batch Engine & Live Dynamic Concurrency)
- **Modular File-Hoster Direct-Link Resolver (`vayulyn-core::resolver`):** Automatically detects HTML download landing pages (`text/html`, including `window.open(".../dl/...")`, `<a download>`, MediaFire, Pixeldrain `/u/<id>`, Dropbox, GitHub `blob`, Google Drive) and resolves them to direct binary streams while preserving `Referer` and session cookies — plus explicit CAPTCHA/anti-bot and offline/deleted detection so broken HTML pages are never saved as corrupted archives.
- **Smart Multi-Part HTML Package Analyzer (`vayulyn-core::batch`):** Extracts human-readable filenames from URL `#fragment` tags (e.g., `https://host/id#Archive.part01.rar`) and `<a>` anchor labels, parses part numbers (`.part01`..`.part42`), separates **Core Parts** from **Optional / Bonus / Voiceover** files, and auto-suggests a clean **Package Subfolder** name.
- **Live Dynamic Concurrency Gate (`ConcurrencyGate` in `engine.rs`):** Changing **Max Concurrent Downloads (`1` – `16`)** in the Top Toolbar, Batch Modal, or Settings now takes effect **immediately at runtime** without restarting — and supports instant cancellation of queued items.
- **Instant Lazy Batch Queueing + Just-In-Time Resolution + Auto-Refresh:** Queueing 50+ multi-part links persists instantly (`queue_download_lazy`) with zero UI freeze, resolves fresh short-lived hoster tokens Just-In-Time right when each item's slot starts, automatically re-resolves once if a token expires (`403`/`410`) mid-download, and supports **Duplicate Policy** (`Skip Existing` / `Auto-Rename` / `Overwrite`).
- **Complete Batch LinkGrabber Pro Controls (`AddDownloadModal.tsx`, `App.tsx`):** Added Package Subfolder, live Max Concurrent Downloads, Connections/File, Per-File Speed Cap, Duplicate Policy, Auto-Resolve Hoster toggle, Core vs Optional quick filters, filename search, Part Range picker (`1..20`), and live `Max: N` selector in the top toolbar.

## [0.8.0] - 2026-12-08

### Redesigned (Calm White-Dominant Precision Utility UI/UX — Zero AI-Slop Aesthetics)
- **Calm Paper-White Design Token System (`index.css`):** Replaced the neon-cyan dark-navy SaaS styling with a restrained, native-utility palette defaulting to crisp Light Mode (`#FFFFFF` canvas, `#F8F9FA` chrome, `1px` `#E4E6EA` hairlines, `#18181B` ink primary actions, single `#2563EB` steel-blue active transfer accent, zero glowing gradients) alongside a cohesive Neutral Graphite Dark Mode (`#121315`) persisted in `localStorage`.
- **High-Density Native Table View & Toolbar (`App.tsx`):** Replaced floating rounded cards with a crisp hairline-divided transfer table with sticky column headers, file-type icons, `tabular-nums` alignment on all speeds/sizes/ETAs, live sidebar category counters, sorting (*Newest / Name / Size / Progress*), bulk queue controls (*Resume All / Pause All / Clear Done*), 1-click Copy URL, and global keyboard shortcuts (`Ctrl+N`, `Ctrl+K`, `Ctrl+V`, `Esc`).
- **Collapsible Bottom Inspector Drawer:** Added expand/collapse toggle across **Overview**, **Segments**, **Speed Graph** (hairline gridlines), and **Logs** tabs so users can maximize transfer list space or inspect telemetry on demand.
- **Unified Calm White Browser Extension (`apps/browser-extension/`):** Aligned `popup.css`, `content.css` floating video button, and badge colors to the exact same paper-white + charcoal ink visual language.

## [0.7.2] - 2026-12-07

### Added & Fixed (Resilient Format Fallback, 1-Click FFmpeg Auto-Install & Persistent Diagnostics Console)
- **Fixed `Requested format is not available` on Modern YouTube (`hooks.rs`, `AddDownloadModal.tsx`):** Replaced strict single-stream format selection with a resilient fallback chain (`best[ext=mp4]/best/bv*[ext=mp4]+ba[ext=m4a]/bv*+ba/b`) plus an automatic native-default retry if a requested format is missing, and upgraded 1080p/720p presets to support adaptive-only videos.
- **1-Click `FFmpeg` Auto-Installer (`install_ffmpeg_sidecar`):** Added built-in 1-click download & safe extraction of official `ffmpeg.exe` + `ffprobe.exe` into `%LOCALAPPDATA%\Vayulyn\bin` right from the Video tab and Settings modal — unlocking lossless 1080p/4K MP4 muxing, MP3 extraction, HLS remuxing, and partial clipping with zero manual setup.
- **Persistent Rotating Diagnostics Logger & Live Log Console (`diagnostics.rs`, `App.tsx`):**
  - Writes structured logs (`INFO`/`WARN`/`ERROR`/`DEBUG` + component + raw stderr details) to `%LOCALAPPDATA%\Vayulyn\logs\vayulyn.log` (auto-rotates at 5 MiB).
  - Added a live **Logs** tab in the bottom inspector with level filters, search box, error counter badge, 1-click **Copy Report** (Markdown snapshot of OS, sidecars, settings, and last 80 logs), **Open Log Folder**, and global frontend error forwarding.
- **Real Retry for Failed/Paused `yt-dlp` Downloads:** Clicking Play/Retry on a failed or paused `media-*` row now re-runs the saved `MediaJobSpec` instead of only checking SQLite.

## [0.7.1] - 2026-12-07

### Fixed (Duplicate Video Downloads, Real Process Cancel & No-FFmpeg MP4 Fallback)
- **Strict Media Deduplication & Concurrency Cap (`lib.rs`):** Added an active-media registry (`dedup_key`) that prevents duplicate `yt-dlp.exe` processes from ever spawning for the same video URL/format and enforces `max_concurrent_downloads` via a Tokio semaphore so playlists queue cleanly instead of launching 10+ parallel processes.
- **Real Pause / Cancel / Delete for `yt-dlp` Downloads (`MediaCancelHandle`):** Clicking Pause or Delete on any `media-*` download now terminates the entire Windows child process tree (`taskkill /F /T /PID` with `CREATE_NO_WINDOW`) immediately instead of leaving orphan background downloads.
- **Smart Single-Video vs Playlist Selection (`hooks.rs`, `AddDownloadModal.tsx`):** YouTube Radio/Mix URLs (`list=RD...`) on `/watch?v=` now probe only the single video, `playlist_entries` are deduplicated by URL, and playlists only pre-select the currently watched video (1 item) by default instead of all items.
- **Automatic Playable Single-File MP4 Fallback Without `FFmpeg`:** When `FFmpeg` is not installed on the host, Vayulyn automatically selects `best[ext=mp4]/best` (combined video + audio) or `m4a` audio instead of leaving unmerged separate `.f401.mp4` and `.f251.webm` files.

## [0.7.0] - 2026-12-07

### Added & Fixed (Silent Execution, Pro Telemetry, Partial Downloads & JDownloader-Pro HTML LinkGrabber)
- **Zero CMD Window Popup on Windows (`CREATE_NO_WINDOW`):** Applied `std::os::windows::process::CommandExt::creation_flags(0x0800_0000)` across every child process (`yt-dlp.exe`, `ffmpeg.exe`, `shutdown.exe`, `cmd /C start`) with `#![forbid(unsafe_code)]`, completely eliminating black terminal pop-ups during video downloads, probing, muxing, and file launch.
- **Pro Transfer Inspector & Live Technical Telemetry:** Added a 3-tab bottom inspector (**Overview & Telemetry** | **Segments Table** | **Speed Graph**) tracking **Current Speed**, **Average Speed**, **Peak Speed**, **ETA**, **Active / Max Connections**, **Elapsed Time**, **Started At**, **Finished At**, **Content-Type**, **ETag / Checksum**, and a live per-segment byte-range progress table.
- **Configurable Engine Performance Tuning + Optimal Defaults:** Expanded `SettingsModal` and `settings.json` to configure Max Concurrent Downloads (`3`), Default Connections/File (`8`), Min Dynamic Split Size (`512 KiB`), Max Retries/Segment (`6`), Connect Timeout (`20s`), and Read Timeout (`30s`), plus a 1-click **Optimal Defaults** reset button.
- **Selective & Partial Media Downloads:** Added **Partial Clip Time Range** (`--download-sections`, e.g., `00:30-02:15`), Video+Audio / Video-Only / Audio-Only stream choices, and **Selective Playlist Checkboxes** (`--flat-playlist`) so users can pick individual videos from a playlist.
- **Auto-Detect Download Sensitivity Slider (`0%–100%`) in MV3 Extension:** Added a granular sensitivity slider (`0%` Manual, `25%` Rare/Conservative, `50%` Optimal Default, `75%` Aggressive, `100%` Catch-All) plus custom excluded domains and 1-click **"Grab All Page Links"** DOM extraction.
- **JDownloader-Pro HTML/JSON/Markdown Deep LinkGrabber & Live Link Verifier:** Rewrote `vayulyn-core::batch` (`extract_grabbed_links`, `verify_batch_urls`) to extract and unescape links from copied raw HTML (`href`, `src`, `data-url`, `&amp;`), JSON (`\/`), Markdown, and IDM patterns, classify categories, filter web noise (`.css`/`.js`), and concurrently probe Online/Offline status, true filenames, file sizes, and multi-segment support before selectively queuing downloads.

## [0.6.0] - 2026-12-07

### Fixed & Improved (Seamless Browser Integration & Live Video Queue)
- **Reliable Browser Interception (`onDeterminingFilename`):** Captures all real downloads including token-based URLs without path extensions (GitHub Releases, Google Drive, MediaFire, CDNs), with full Cookie/Referer/User-Agent bridging, Chrome Notifications, and graceful fallback when Desktop is offline.
- **IDM-Style Confirmation Dialog + AB DM-Style Silent Mode:** `/api/v1/intercept` brings Vayulyn Desktop above the browser and opens an auto-probing confirmation modal by default, or downloads silently in the background when Silent Mode is enabled in the extension popup.
- **Fixed Floating Video Button on YouTube / TikTok / Modern Players:** Replaced `target.closest("video")` with bounding-box coordinate hit-testing + play detection so the floating **"Download with Vayulyn"** overlay works reliably even above transparent player `<div>` overlays.
- **Live Streaming Progress for `yt-dlp` Video Downloads:** `download_ytdlp_media_streaming` parses real-time percent, speed, and ETA into Vayulyn's main download list (with Open File / Show in Folder) instead of blocking the modal.
- **Right-Click "Download Selected Links (Batch)" & "Grab Page Video":** Added batch link selection forwarding (`/api/v1/batch`) and 1-click page video grabbing in the MV3 extension popup and context menu.
- **3-Stage Resilient HTTP Prober:** Added plain `GET` header-only fallback when eccentric servers reject both `HEAD` and `Range: bytes=0-0`.

## [0.5.0] - 2026-12-07

### Performance & Reliability (Heavy-Duty Overhaul)
- **256 KiB Write-Coalescing Buffer (`vayulyn-core::engine`):** Coalesces small HTTP stream chunks before OS positional writes, cutting disk syscalls & threadpool hops by 16–32x and boosting 5-file concurrent queue throughput by **+61.4%** (`88.4 -> 142.7 MiB/s`).
- **Full-Speed AIMD Startup Ramp-Up:** Immediately scales dynamic bisection up to the requested connection count (`-c 8` actually reaches 8 active sockets instead of stalling at 4), improving per-socket-throttled downloads by **+60.2%** (`6.03 -> 9.66 MiB/s`) while retaining instant 50% multiplicative backoff on HTTP `429`/`503`.
- **Non-Blocking SQLite WAL Checkpoints:** Periodic segment state flushes run on `spawn_blocking` so heavy disk writes never stall Tokio network workers.
- **Anti-Truncation HTTP Reader (`companion.rs`):** Loopback companion bridge now reads full `Content-Length` bodies across multi-packet TCP frames (fixing truncation on large browser `Cookie` headers).
- **Persistent Settings & Proxy UI (`settings.json`):** Global speed limit, Auto-Sort, Auto-Extract ZIP, Auto-Shutdown, and Custom Proxy URL (`http://`/`socks5://`) now persist across app restarts in `%LOCALAPPDATA%\Vayulyn\settings.json`; fixed clean overwrite for 1-click `yt-dlp.exe` sidecar installation.
- **Heavy-Duty Benchmark Harness (`heavy_duty_bench.rs`):** Added reproducible 256 MiB, per-socket throttle + tail-latency, and 5×32 MiB concurrent queue stress tests.

## [0.4.0] - 2026-12-07

### Added
- **Desktop Video Grabber (1,000+ Sites via `yt-dlp`) with 1-Click Auto-Install:**
  - Dedicated **Video (1,000+ Sites)** tab inside Vayulyn Desktop with quality selector (4K/1080p/720p/Best Audio MP3) and 1-click official `yt-dlp.exe` auto-installer into `%LOCALAPPDATA%\Vayulyn\bin`.
- **Batch URL Pattern Expander & Smart Clipboard LinkGrabber (`vayulyn-core::batch`):**
  - Supports IDM-style numeric (`[01..10]`) & alphabetic (`[a..e]`) patterns, messy multi-URL clipboard scraping, and 1-click **Paste URL** routing (auto-detects direct files, video sites, or batch lists).
- **HLS AES-128 Decryption & MPEG-DASH (`.mpd`) Dual-Track Engine (`vayulyn-core::hls`, `vayulyn-core::dash`):**
  - RFC 8216 `METHOD=AES-128` CBC/PKCS#7 decryption + DASH `.mpd` video+audio track extraction & lossless `FFmpeg` muxing.
- **IDM-Style Floating Video Overlay in MV3 Browser Extension:**
  - `content.js` renders a floating **"Download with Vayulyn"** pill over hovered HTML5 `<video>` players and dispatches directly to Desktop Companion (`/api/v1/enqueue` or `/api/v1/media`).
- **Post-Download Automation, Queue Scheduler & Custom Headers/SOCKS5 Proxy:**
  - Zip-Slip safe `.zip` auto-extractor (`extract_zip_safe`), Auto-Sort into category folders, Queue Scheduler (`HH:MM`), Auto-Shutdown PC on queue completion, custom HTTP headers editor, and `http://`/`socks5://` proxy support.

## [0.3.0] - 2026-12-07

### Added
- **Multi-Mirror Failover Engine (`vayulyn-core::mirror` & `vayulyn mirror` CLI):**
  - Concurrently probes candidate mirror URLs, ranks healthy range-capable mirrors by latency, and automatically fails over on `5xx`/dead mirrors (verified by E2E failover test).
- **Post-Download Automation Hooks & Sidecar Adapters (`vayulyn-core::hooks`):**
  - Automatic category-based folder sorting (`Videos`, `Audio`, `Archives`, `Programs`, `Documents`, `Images`).
  - Automatic `FFmpeg` / `yt-dlp` host detection and lossless `.ts -> .mp4` (`ffmpeg -c copy -movflags +faststart`) remuxing after HLS downloads.
- **Linux Desktop Release Matrix & Scoop Manifest:**
  - `.github/workflows/release.yml` now builds **Linux `.deb` & `.AppImage`** alongside **Windows `.msi` & NSIS `.exe`**, **Browser Extension MV3 `.zip`**, and **Windows/Linux CLI + Native Host**.
  - Added `packaging/scoop/vayulyn.json` package manifest.

## [0.2.0] - 2026-12-07

### Added
- **HLS (`.m3u8`) Adaptive Stream Engine (`vayulyn-core::hls` & `vayulyn hls` CLI):**
  - Parses both Master Playlists (`#EXT-X-STREAM-INF`, automatic highest-bandwidth selection) and Media Playlists (`#EXTINF`, `#EXT-X-MAP`, RFC 3986 relative URI resolution).
  - Parallel segment fetcher with retry recovery, atomic part-file finalization, and E2E SHA-256 verification test.
- **Manifest V3 Browser Extension (`apps/browser-extension`):**
  - Context-aware download interception (filters out tiny assets and OS/browser auto-updaters) with full session Cookie, `Referer`, and `User-Agent` bridging.
  - Real-time per-tab HLS (`.m3u8`) & DASH (`.mpd`) media stream sniffer with 1-click Grab popup and right-click *"Download with Vayulyn"* menu.
- **Native Messaging Host (`crates/native-host`) & Desktop Companion Bridge:**
  - Lightweight `stdio` Native Messaging bridge (`u32 LE` binary framing + 1 MiB guard) and loopback-only (`127.0.0.1:47892`) companion bridge inside Vayulyn Desktop.
- Release pipeline now bundles `vayulyn-native-host.exe` and `vayulyn-browser-extension-mv3.zip` alongside Windows Desktop installers.

## [0.1.0] - 2026-12-07

### Added
- **Production Async Core Engine (`vayulyn-core`):**
  - Async HTTP/1.1 & HTTP/2 client (`tokio` + `reqwest` + `rustls-tls-native-roots`) with `HEAD` + partial `GET` (`Range: bytes=0-0`) capability probing and RFC 5987/6266 `Content-Disposition` filename extraction.
  - Race-free **Dynamic In-Half File Segmentation** (`SegmentPlanner`) with atomic in-flight byte reservation and work-stealing across parallel workers.
  - **Zero-Assembly Random-Access Disk Writer** (`PartFileWriter`) writing directly to pre-allocated `.vayulyn.part` byte offsets with atomic final rename (0-second assembly delay, `#![forbid(unsafe_code)]`).
  - **SQLite WAL Crash-Safe State Store** (`StateStore`) persisting download metadata, segment checkpoints, queue state, and automatic crash recovery on startup.
  - **Adaptive AIMD Concurrency Controller** & **Token-Bucket Speed Limiter** (`throttle`) to scale connections politely and survive HTTP `429`/`503` backpressure.
  - **Resume Consistency Guard** (`ETag` / `Last-Modified` / `Content-Length` validation), **One-Click Smart Link Refresh**, exponential backoff auto-retry, graceful single-stream fallback, and streaming **SHA-256 / BLAKE3** integrity verification.
  - **9-Scenario E2E Torture Test Suite** proving bit-for-bit SHA-256 integrity under mid-stream TCP drops, HTTP `429` throttling, redirects, malicious headers, engine restarts, ETag changes, expired `403` links, and checksum mismatches.
- **Windows Desktop Application (`apps/desktop` — Tauri v2 + React/TypeScript/TailwindCSS):**
  - Modern Dark/Light UI with bilingual support (**English default** + **Bahasa Indonesia** toggle).
  - Real-time **Multi-Segment Visualizer Bar**, **Live Throughput Sparkline**, category filters, URL auto-probe modal, global & per-download speed limiter, One-Click Smart Link Refresh dialog, and Windows System Tray integration.
- **Production CLI (`vayulyn-cli`):** `probe`, `download`, `resume`, `list`, and `verify` commands with live progress and graceful `Ctrl+C` pause checkpointing.
- **Automated CI/CD & GitHub Releases:** GitHub Actions workflows for Core/CLI tests, Windows Tauri Desktop checks, and automated `.msi` / NSIS `.exe` / CLI `.zip` / `.tar.gz` + `SHA256SUMS` releases.
