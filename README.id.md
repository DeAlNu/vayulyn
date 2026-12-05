<div align="center">

# Vayulyn

**Secepat angin, semulus aliran air.**

*Download manager generasi baru yang aman secara memori (*memory-safe*) dan lintas platform, dibangun dengan Rust + Tauri v2 — dirancang untuk menutup seluruh celah teknis, keamanan, dan keterbatasan platform dari download manager lawas.*

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Status: Pengembangan Aktif](https://img.shields.io/badge/Status-Fase%200%20%E2%86%92%20Alpha-emerald.svg)](#peta-jalan-roadmap)
[![Core: Rust](https://img.shields.io/badge/Core-Rust-orange.svg)](https://www.rust-lang.org/)
[![UI: Tauri v2 + React](https://img.shields.io/badge/App-Tauri%20v2-24C8DB.svg)](https://v2.tauri.app/)
[![CI](https://github.com/DeAlNu/vayulyn/actions/workflows/ci.yml/badge.svg)](https://github.com/DeAlNu/vayulyn/actions/workflows/ci.yml)

[English 🇬🇧](README.md) | **Bahasa Indonesia**

</div>

---

## Mengapa Vayulyn?

Nama **Vayulyn** memadukan **Vayu** (*Sanskerta: angin cepat yang tak terbendung*) dan **Lyn** (*Celtic kuno: aliran air yang dalam dan jernih*).

*Download manager* desktop klasik seperti Internet Download Manager (IDM) memelopori **Dynamic File Segmentation** dan *media sniffing* browser. Namun, warisan arsitektur C++ tertutup khusus Windows selama puluhan tahun menyisakan banyak celah: *freeze* di tahap "Assembling the file" 99%, penulisan ganda yang membebani SSD, celah keamanan memori (CVE), hambatan WAF/Cloudflare, keterbatasan protokol modern, serta maraknya *crack* ilegal yang disisipi malware.

**Vayulyn** dibangun dari awal untuk menyamai kecepatan IDM sekaligus **melampauinya**:

| Kendala di Download Manager Lawas | Solusi Arsitektur Vayulyn |
| :--- | :--- |
| **Freeze di 99% ("Assembling the file") & boros SSD** | **Zero-Assembly Random-Access Disk I/O** — setiap worker menulis langsung ke *byte offset* file tujuan (`0 detik` waktu penggabungan). |
| **Terkunci di Windows saja** | **1 Shared Rust Core** untuk **Windows**, **Android**, **Linux**, dan **CLI/Daemon** (melalui Tauri v2). |
| **Risiko korupsi memori C/C++ & malware crack** | **100% Open-Source & Memory-Safe Rust** (`#![forbid(unsafe_code)]` di core) — transparan, gratis selamanya, bebas risiko *crack*. |
| **Kena rate-limit `429` akibat koneksi paralel membabi-buta** | **Adaptive AIMD Concurrency** — menaikkan/menurunkan jumlah koneksi secara cerdas mengikuti respons server & *throughput* nyata. |
| **Repot saat "Expired Link" di tengah unduhan besar** | **One-Click Smart Link Refresh** — menyimpan halaman sumber dan otomatis menukar URL baru tanpa kehilangan progres unduhan. |
| **Protokol terbatas & tidak terhubung antar perangkat** | **Arsitektur Plugin Modular** — rencana dukungan HLS/DASH + FFmpeg muxing, adapter `yt-dlp`, BitTorrent/Magnet, verifikasi otomatis SHA-256/BLAKE3, dan sinkronisasi LAN Desktop ↔ Android. |

---

## Ringkasan Arsitektur

Vayulyn memisahkan secara tegas antara **Core Engine (Otak)** dan **UI Shell (Antarmuka)** agar seluruh platform berbagi mesin pengunduhan yang sama persis:

```text
vayulyn/
├── crates/
│   ├── core/                # Engine Rust bersama: dynamic bisection, zero-assembly I/O, sanitizer, state
│   ├── cli/                 # Klien terminal cepat untuk pengujian engine & lingkungan headless
│   └── native-host/         # (Direncanakan) Jembatan Native Messaging stdio untuk ekstensi browser
├── apps/
│   ├── desktop/             # (Direncanakan) Aplikasi Tauri v2 (Windows -> Android -> Linux) + UI React/TS
│   └── browser-extension/   # (Direncanakan) Ekstensi Manifest V3 (Chrome, Edge, Firefox)
├── docs/
│   ├── architecture/        # Desain arsitektur teknis
│   └── learning-journal/    # Jurnal belajar & panduan hands-on langkah demi langkah
└── .github/                 # Alur CI otomatis, template Issue & PR
```

Detail desain teknis lengkap tersedia di [ARCHITECTURE.md](ARCHITECTURE.md).

---

## Peta Jalan (Roadmap)

- [x] **Fase 0 — Fondasi:** Monorepo workspace, `vayulyn-core` (*dynamic bisection* & *security-first filename sanitizer*), dokumentasi dwibahasa (EN/ID), dan pipeline CI.
- [ ] **Fase 1 — MVP Desktop Windows:** Engine asinkron HTTP/1.1–2 (`tokio` + `reqwest`), *zero-assembly disk writer*, *crash-safe resume* berbasis SQLite WAL, dan antarmuka Tauri v2 + React/Tailwind (Dark/Light, EN/ID, visualisasi segmen *real-time*).
- [ ] **Fase 2 — Setara IDM (Browser & Media):** Ekstensi Browser Manifest V3 + `stdio` Native Messaging Host, *sniffer* HLS (`.m3u8`) & DASH (`.mpd`) + muxer FFmpeg, Penjadwal Antrean (*Queue Scheduler*), *Speed Limiter*, dan *One-Click Smart Link Refresh*.
- [ ] **Fase 3 — Melampaui IDM:** *Adaptive AIMD Concurrency*, HTTP/3 (QUIC), verifikasi *checksum* otomatis (SHA-256 / BLAKE3), plugin `yt-dlp`, dukungan BitTorrent/Magnet, dan otomasi pasca-unduh (*hooks*).
- [ ] **Fase 4 — Ekspansi Lintas Platform:** Aplikasi Android (*Scoped Storage*, *Share-Sheet*, *Foreground Service*), paket Linux (AppImage, `.deb`, `.rpm`), serta sinkronisasi LAN Desktop ↔ Android.

---

## Mulai Cepat (Pengembangan)

### Prasyarat
- [Rust](https://www.rust-lang.org/tools/install) (stable, edisi 2021+)
- Git

### Build & Uji Core Engine

```bash
git clone https://github.com/DeAlNu/vayulyn.git
cd vayulyn

# Jalankan unit test (Dynamic Bisection & Filename Sanitizer)
cargo test --workspace

# Jalankan demo CLI
cargo run -p vayulyn-cli
```

---

## Keamanan & Lisensi

- **Keamanan:** Menemukan celah keamanan? Silakan baca [SECURITY.md](SECURITY.md) sebelum membuka *issue* publik.
- **Lisensi:** Dirilis di bawah [Lisensi MIT](LICENSE). Hak Cipta © 2026 [DeAlNu](https://github.com/DeAlNu).
