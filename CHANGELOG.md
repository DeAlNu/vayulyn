# Changelog

All notable changes to **Vayulyn** will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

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
