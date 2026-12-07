# Changelog

All notable changes to **Vayulyn** will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- **M1 — Production Async Core Engine (`vayulyn-core`):**
  - Async HTTP/1.1 & HTTP/2 client (`tokio` + `reqwest` + `rustls-tls-native-roots`) with `HEAD` + partial `GET` (`Range: bytes=0-0`) capability probing and RFC 5987/6266 `Content-Disposition` filename extraction.
  - Race-free **Dynamic In-Half File Segmentation** (`SegmentPlanner`) with atomic in-flight byte reservation and work-stealing across parallel workers.
  - **Zero-Assembly Random-Access Disk Writer** (`PartFileWriter`) writing directly to pre-allocated `.vayulyn.part` byte offsets with atomic final rename (0-second assembly delay, `#![forbid(unsafe_code)]`).
  - **SQLite WAL Crash-Safe State Store** (`StateStore`) persisting download metadata, segment checkpoints, queue state, and automatic crash recovery on startup.
  - **Adaptive AIMD Concurrency Controller** & **Token-Bucket Speed Limiter** (`throttle`) to scale connections politely and survive HTTP `429`/`503` backpressure.
  - **Resume Consistency Guard** (`ETag` / `Last-Modified` / `Content-Length` validation), **One-Click Smart Link Refresh** (`refresh_link`), exponential backoff auto-retry, graceful single-stream fallback, and streaming **SHA-256 / BLAKE3** integrity verification.
  - **9-Scenario E2E Torture Test Suite** (`crates/core/tests/e2e_torture.rs`) proving bit-for-bit integrity under mid-stream TCP drops, HTTP `429` throttling, redirects, malicious headers, engine restarts, ETag changes, expired `403` links, and checksum mismatches.
- **M1 — Production CLI (`vayulyn-cli`):** `probe`, `download`, `resume`, `list`, and `verify` subcommands with live progress output and graceful `Ctrl+C` pause checkpointing.
- Initial bilingual documentation (`README.md` EN default + `README.id.md` ID) and CI workflow (`windows-latest`, `ubuntu-latest`).
