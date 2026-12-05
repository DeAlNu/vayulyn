<div align="center">

# Vayulyn

**Swift as wind, seamless as water.**

*A next-generation, memory-safe, cross-platform download manager engineered in Rust + Tauri v2 — built to close the technical, security, and platform gaps of legacy download managers.*

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Status: Active Development](https://img.shields.io/badge/Status-Phase%200%20%E2%86%92%20Alpha-emerald.svg)](#roadmap)
[![Core: Rust](https://img.shields.io/badge/Core-Rust-orange.svg)](https://www.rust-lang.org/)
[![UI: Tauri v2 + React](https://img.shields.io/badge/App-Tauri%20v2-24C8DB.svg)](https://v2.tauri.app/)
[![CI](https://github.com/DeAlNu/vayulyn/actions/workflows/ci.yml/badge.svg)](https://github.com/DeAlNu/vayulyn/actions/workflows/ci.yml)

**English** | [Bahasa Indonesia 🇮🇩](README.id.md)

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
│   ├── architecture/        # Technical architecture & design decisions
│   └── learning-journal/    # Step-by-step engineering & build-in-public guides
└── .github/                 # CI workflows, issue & PR templates
```

Read the full technical design in [ARCHITECTURE.md](ARCHITECTURE.md).

---

## Roadmap

- [x] **Phase 0 — Foundation:** Monorepo workspace, `vayulyn-core` dynamic bisection & security-first filename sanitizer, bilingual docs, CI pipeline.
- [ ] **Phase 1 — Windows Desktop MVP:** Async HTTP/1.1–2 segmented engine (`tokio` + `reqwest`), zero-assembly disk writer, SQLite WAL crash-safe resume, Tauri v2 + React/Tailwind UI (Dark/Light, EN/ID, live segment visualizer).
- [ ] **Phase 2 — IDM Parity:** Manifest V3 Browser Extension + `stdio` Native Messaging Host, HLS (`.m3u8`) / DASH (`.mpd`) sniffer + FFmpeg muxer, Queue Scheduler, Speed Limiter, One-Click Smart Link Refresh.
- [ ] **Phase 3 — Beyond IDM:** Adaptive AIMD concurrency, HTTP/3 (QUIC), Auto Checksum (SHA-256 / BLAKE3), `yt-dlp` plugin, BitTorrent/Magnet support, post-download automation hooks.
- [ ] **Phase 4 — Cross-Platform Expansion:** Android app (Scoped Storage, Share-Sheet capture, Foreground Service), Linux packaging (AppImage, `.deb`, `.rpm`), and Desktop ↔ Android LAN sync.

---

## Quick Start (Development)

### Prerequisites
- [Rust](https://www.rust-lang.org/tools/install) (stable, edition 2021+)
- Git

### Build & Test the Core Engine

```bash
git clone https://github.com/DeAlNu/vayulyn.git
cd vayulyn

# Run unit tests (Dynamic Bisection & Filename Sanitizer)
cargo test --workspace

# Run the CLI demo
cargo run -p vayulyn-cli
```

---

## Security & License

- **Security:** Found a vulnerability? Please review [SECURITY.md](SECURITY.md) before opening a public issue.
- **License:** Distributed under the [MIT License](LICENSE). Copyright © 2026 [DeAlNu](https://github.com/DeAlNu).
