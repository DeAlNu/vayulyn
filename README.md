<div align="center">

# Vayulyn

**Swift as wind, seamless as water.**

*A next-generation, memory-safe, cross-platform download manager engineered in Rust + Tauri v2 — built to close the technical, security, and platform gaps of legacy download managers.*

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Release](https://img.shields.io/github/v/release/DeAlNu/vayulyn?color=06b6d4&label=Release)](https://github.com/DeAlNu/vayulyn/releases/latest)
[![Core: Rust](https://img.shields.io/badge/Core-Rust-orange.svg)](https://www.rust-lang.org/)
[![UI: Tauri v2 + React](https://img.shields.io/badge/App-Tauri%20v2-24C8DB.svg)](https://v2.tauri.app/)
[![CI](https://github.com/DeAlNu/vayulyn/actions/workflows/ci.yml/badge.svg)](https://github.com/DeAlNu/vayulyn/actions/workflows/ci.yml)

**English** | [Bahasa Indonesia 🇮🇩](README.id.md)

[⬇️ Download Latest Release (Windows Installer & CLI)](https://github.com/DeAlNu/vayulyn/releases/latest)

</div>

---

## Why Vayulyn?

The name **Vayulyn** combines **Vayu** (*Sanskrit: unstoppable swift wind*) and **Lyn** (*Celtic: deep, crystal-clear flowing water*).

Classic desktop download managers like Internet Download Manager (IDM) pioneered **Dynamic File Segmentation** and browser media sniffing, but decades of proprietary Windows-only C++ legacy left major gaps: 99% disk assembly freezes, double SSD writes, memory-safety CVEs, TLS/WAF friction, lack of modern protocols, and risky unofficial cracks.

**Vayulyn** is designed from the ground up to deliver IDM-class speed while going **beyond IDM**:

| Challenge in Legacy Downloaders | How Vayulyn Solves It |
| :--- | :--- |
| **99% "Assembling the file" freeze & SSD wear** | **Zero-Assembly Random-Access Disk I/O** — workers write directly to pre-allocated byte offsets in the target file (`0s` assembly delay). |
| **Windows-only lock-in** | **One Shared Rust Core** powering **Windows**, **Android**, **Linux**, and a headless **CLI/Daemon** (via Tauri v2). |
| **C/C++ memory corruption risks & cracks** | **100% Open-Source & Memory-Safe Rust** (`#![forbid(unsafe_code)]` in core) — auditable, free forever, zero malware crack risk. |
| **Blind multi-socket `429` rate-limiting** | **Adaptive AIMD Concurrency** — dynamically scales parallel connections up or down based on server throughput and backpressure. |
| **Manual "Expired Link" resume headache** | **One-Click Smart Link Refresh** — remembers the origin page and automatically swaps fresh signed URLs without losing downloaded bytes. |
| **Limited protocols & isolated desktop app** | **Modular Plugin Architecture** — planned support for HLS/DASH + FFmpeg muxing, `yt-dlp` adapter, BitTorrent/Magnet, SHA-256/BLAKE3 verification, and Desktop ↔ Android LAN sync. |

---

## Architecture Overview

Vayulyn strictly separates the **Core Engine** from the **UI Shell** so every platform shares identical, battle-tested download mechanics:

```text
vayulyn/
├── crates/
│   ├── core/                # Shared Rust engine: dynamic bisection, zero-assembly I/O, sanitizer, state
│   ├── cli/                 # Fast terminal client for engine testing & headless environments
│   └── native-host/         # (Planned) Browser Native Messaging stdio bridge
├── apps/
│   ├── desktop/             # (Planned) Tauri v2 app (Windows -> Android -> Linux) + React/TS UI
│   └── browser-extension/   # (Planned) Manifest V3 extension (Chrome, Edge, Firefox)
├── docs/
│   └── architecture/        # Technical architecture & design decisions
└── .github/                 # CI/CD & release workflows, issue templates
```

Read the full technical design in [ARCHITECTURE.md](ARCHITECTURE.md).

---

## Roadmap

- [x] **M0 — Foundation:** Monorepo workspace, security-first filename sanitizer, bilingual docs, CI pipeline.
- [x] **M1 — Production Core Engine (`v0.1.0`):** Async HTTP/1.1–2 engine (`tokio` + `reqwest`), race-free Dynamic Bisection, Zero-Assembly `.vayulyn.part` writer, SQLite WAL crash-safe resume, Adaptive AIMD concurrency, SHA-256/BLAKE3 verification, CLI, and 9-scenario E2E torture test suite.
- [x] **M2 & M3 — Windows Desktop App & First Release (`v0.1.0`):** Tauri v2 + React/TS/Tailwind UI (Dark/Light, EN/ID, live segment visualizer, speed sparkline, system tray, One-Click Smart Link Refresh) + automated GitHub Releases (`.msi`, NSIS `.exe`, CLI `.zip`/`.tar.gz`, `SHA256SUMS`).
- [x] **M4 — IDM Parity (`v0.2.0`):** Manifest V3 Browser Extension (Chrome/Edge/Firefox) + `stdio` Native Messaging Host + loopback companion bridge + HLS (`.m3u8`) parallel stream engine & media sniffer.
- [x] **M5 — Beyond IDM (`v0.3.0`):** Multi-Mirror failover engine, automatic category sorting & `FFmpeg`/`yt-dlp` sidecar adapters (lossless `.ts -> .mp4` remux), Scoop manifest, and **Linux Desktop (`.AppImage` / `.deb`)** automated release matrix.
- [x] **M5.5 — Full Windows Desktop Power Suite (`v0.4.0` – `v0.7.0`):** Integrated `yt-dlp` Video/Playlist/Clip Grabber (1,000+ sites, silent `CREATE_NO_WINDOW` execution, 1-click install), JDownloader-Pro HTML/JSON Batch LinkGrabber + Concurrent Live Link Verifier, Pro Technical Telemetry & Per-Segment Inspector, Configurable Engine Tuning with Optimal Defaults, MV3 Browser Extension (`0%–100%` Auto-Detect Sensitivity slider, IDM Confirmation & Silent modes, Floating Video Button), HLS **AES-128** & **DASH (`.mpd`)**, Zip-Slip safe `.zip` auto-extract, Auto-Sort, Queue Scheduler, Auto-Shutdown, Custom Headers & SOCKS5 Proxy.
- [ ] **M6 — Cross-Platform Expansion (`v1.0.0`):** Android app (`.apk`, Scoped Storage, Share-Sheet capture, Foreground Service), BitTorrent/Magnet, HTTP/3 (QUIC), and Desktop ↔ Android LAN sync.

---

## Quick Start (Development)

### Prerequisites
- [Rust](https://www.rust-lang.org/tools/install) (stable, edition 2021+)
- Git

### Build & Test Locally

```bash
git clone https://github.com/DeAlNu/vayulyn.git
cd vayulyn

# Run all 15 unit tests + 9 E2E torture tests
cargo test --workspace

# Download a file from the terminal
cargo run -p vayulyn-cli -- download https://example.com/file.zip -c 8

# Run the Windows Desktop App (Tauri v2)
cd apps/desktop
npm ci
npm run tauri dev
```

---

## Security & License

- **Security:** Found a vulnerability? Please review [SECURITY.md](SECURITY.md) before opening a public issue.
- **License:** Distributed under the [MIT License](LICENSE). Copyright © 2026 [DeAlNu](https://github.com/DeAlNu).
